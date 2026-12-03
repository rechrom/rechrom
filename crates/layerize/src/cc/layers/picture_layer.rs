// Translation status: complete
// Copyright 2012 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/picture_layer.h:1-30,36,48,60,70,73-80,91-95;
//         cc/layers/picture_layer.cc:1-26,264.
use super::{
    content_layer_client::ContentLayerClient,
    layer::{
        Layer, LayerContext, LayerObject, LayerRef, LiveFieldRead, LiveFieldWrite,
        MainLayerHostId, PictureLayerRef,
    },
    recording_source::{DisplayItemList, RecordingSource},
};
use crate::{
    adapter::{
        geometry::{Rect, Size},
        layer_tree_host_impl::ContentColorUsage,
        layer_tree_impl::Color4f,
        property_tree::PropertyTreeTransform,
    },
    commit::{
        paint::{node_info::NodeInfo, Picture, RasterSourceStorage},
        push_properties::{MainLayerImpl, MainLayerImplTree},
        skia_region::SkRegion,
        transform::Transform,
        MainFamily,
    },
    runtime::paint::{MicroBenchmark, ObjectTracker},
    cc::{
        base::{
            math_util::MathUtil,
            protected_sequence_synchronizer::{
                ProtectedSequenceForbidden, ProtectedSequenceReadable, ProtectedSequenceWritable,
            },
            region::Region,
        },
        trees::{
            commit_state::CommitState,
            property_ids::kInvalidPropertyNodeId,
        },
    },
};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
type RecordingRead<'a> = LiveFieldRead<RwLockReadGuard<'a, Option<RecordingSource>>, RecordingSource>;
type RecordingWrite<'a> =
    LiveFieldWrite<RwLockWriteGuard<'a, Option<RecordingSource>>, RecordingSource>;

/// Same-package native downcast/derived-construction interface of the
/// PictureLayerImpl push target (cc/layers/picture_layer.cc:43-74).
// Kept: push target the compositor's LayerImpl implements.
pub trait PictureLayerImplTarget: MainLayerImpl<MainFamily> {
    fn set_has_non_animated_image_update_rect(&mut self);
    fn set_gpu_raster_max_texture_size(&mut self, size: Size, tree: &mut Self::ImplContext<'_>);
    fn SetIsBackdropFilterMask(&mut self, value: bool, tree: &mut Self::ImplContext<'_>);
    fn StageNewRasterSourceForCommit(
        &mut self,
        source: Arc<RasterSourceStorage<SkRegion>>,
        invalidation: Region<SkRegion>,
    );
    fn set_should_batch_updated_tiles(&mut self);
}
/// Source cc::ContentLayerClient* is a nonowning virtual interface to the same
/// resident client allocation. Different native clients share this interface.
pub type PictureLayerClient =
    dyn for<'c> ContentLayerClient<DisplayItemList, LayerContext<'c>> + Send + Sync;
pub type PictureLayerClientWeak = Weak<RwLock<PictureLayerClient>>;
// Source: cc/layers/picture_layer.h:81-90.
// Base and recording are resident owning state. client_ is a direct weak Paint
// client allocation, not an ID lookup or owner/host/service backpointer. The
// per-field lock expresses safe access to native unprotected PaintContent fields.
// Optional owned values permit the source derived destructor to run at the last
// native LayerRef release even if a raw Rust allocation borrow still exists.
pub struct PictureLayer {
    base_: Layer,
    client_: RwLock<Option<PictureLayerClientWeak>>,
    is_backdrop_filter_mask_: RwLock<bool>,
    recording_source_: ProtectedSequenceWritable<Option<RecordingSource>>,
    instrumentation_object_tracker_: ProtectedSequenceForbidden<Option<ObjectTracker>>,
    last_updated_invalidation_:
        ProtectedSequenceWritable<Option<Region<SkRegion>>>,
    update_source_frame_number_: ProtectedSequenceReadable<i32>,
}
impl PictureLayer {
    // Source: cc/layers/picture_layer.h:26;
    //         cc/layers/picture_layer.cc:27-29.
    pub fn Create(
        client: Option<PictureLayerClientWeak>,
        c: &mut LayerContext<'_>,
    ) -> PictureLayerRef {
        let layer = LayerRef::FromObject(Self::new(client, c));
        match layer.IntoPicture() {
            Ok(picture) => picture,
            Err(_) => unreachable!("native PictureLayer upcast retains actual derived owner"),
        }
    }
    // Source: cc/layers/picture_layer.h:61;
    //         cc/layers/picture_layer.cc:31-34.
    fn new(client: Option<PictureLayerClientWeak>, c: &mut LayerContext<'_>) -> Self {
        let base = Layer::new(c.Services());
        let recording = RecordingSource::new();
        let tracker = c.Services().CreateObjectTracker(base.id());
        Self {
            base_: base,
            client_: RwLock::new(client),
            is_backdrop_filter_mask_: RwLock::new(false),
            recording_source_: ProtectedSequenceWritable::new(Some(recording)),
            instrumentation_object_tracker_: ProtectedSequenceForbidden::new(Some(tracker)),
            last_updated_invalidation_: ProtectedSequenceWritable::new(Some(Region::default())),
            update_source_frame_number_: ProtectedSequenceReadable::new(-1),
        }
    }
    // Source: cc/layers/picture_layer.h:62;
    //         cc/layers/picture_layer.cc:36.
    fn DestroyMembers(&self, c: &LayerContext<'_>) {
        let sync = self.base_.Synchronization(c);
        // Native members destruct in reverse declaration order: Region, tracker,
        // recording. Explicit take preserves it before the canonical base dtor.
        drop(self.last_updated_invalidation_.Write(&sync).take());
        drop(self.instrumentation_object_tracker_.Write(&sync).take());
        drop(self.recording_source_.Write(&sync).take());
    }
    // Source: cc/layers/picture_layer.h:48.
    pub fn client(&self) -> Option<PictureLayerClientWeak> {
        self.client_.read().unwrap().clone()
    }
    fn Client(&self) -> Arc<RwLock<PictureLayerClient>> {
        self.client()
            .expect("source nonnull ContentLayerClient")
            .upgrade()
            .expect("ContentLayerClient must outlive its native weak binding")
    }
    // Source: cc/layers/picture_layer.h:53-58.
    pub fn GetRecordingSourceForTesting(&self, c: &LayerContext<'_>) -> RecordingRead<'_> {
        LiveFieldRead::new(
            self.recording_source_.Read(&self.base_.Synchronization(c)),
            |r| r.as_ref().expect("native recording owner is alive"),
        )
    }
    pub fn GetRecordingSourceForTestingMutable(
        &self,
        c: &LayerContext<'_>,
    ) -> RecordingWrite<'_> {
        LiveFieldWrite::new(
            self.recording_source_.Write(&self.base_.Synchronization(c)),
            |r| r.as_ref().expect("native recording owner is alive"),
            |r| r.as_mut().expect("native recording owner is alive"),
        )
    }
    // Source: cc/layers/picture_layer.h:71;
    //         cc/layers/picture_layer.cc:76-78.
    fn CreateRasterSource(&self, c: &mut LayerContext<'_>) -> Arc<RasterSourceStorage<SkRegion>> {
        let source = {
            let recording = self.GetRecordingSourceForTesting(c);
            recording.CreateRasterSource()
        };
        self.GetRecordingSourceForTestingMutable(c)
            .ClearNeedsFullReplayForPartialRaster();
        source
    }
    // Source: cc/layers/picture_layer.h:50-51;
    //         cc/layers/picture_layer.cc:100-107.
    pub fn SetForceUpdateRecordingSource(&self, c: &mut LayerContext<'_>) {
        debug_assert!(self.base_.IsPropertyChangeAllowed(c));
        self.GetRecordingSourceForTestingMutable(c)
            .set_force_update();
        self.base_
            .SetNeedsPushProperties(Layer::kChangedGeneralProperty, c);
        if self.base_.draws_content(c) && self.base_.IsAttached() {
            c.HostMut(self.base_.host_id().unwrap())
                .SetNeedsUpdateLayers();
        }
    }
    pub fn SetNeedsFullReplayForPartialRaster(
        &self,
        outer: Rect,
        inner: Rect,
        replay_rect: Rect,
        c: &mut LayerContext<'_>,
    ) {
        self.GetRecordingSourceForTestingMutable(c)
            .SetNeedsFullReplayForPartialRaster(outer, inner, replay_rect);
    }
    // Source: cc/layers/picture_layer.h:31;
    //         cc/layers/picture_layer.cc:174-177.
    pub fn ClearClient(&self, c: &mut LayerContext<'_>) {
        *self.client_.write().unwrap() = None;
        self.base_.UpdateDrawsContent(self, c);
    }
    // Source: cc/layers/picture_layer.h:33-34;
    //         cc/layers/picture_layer.cc:183-190.
    pub fn is_backdrop_filter_mask(&self) -> bool {
        *self.is_backdrop_filter_mask_.read().unwrap()
    }
    pub fn SetIsBackdropFilterMask(&self, value: bool, c: &mut LayerContext<'_>) {
        let mut mask = self.is_backdrop_filter_mask_.write().unwrap();
        if *mask == value {
            return;
        }
        *mask = value;
        drop(mask);
        self.base_.SetNeedsCommit(c);
    }
    // Source: cc/layers/picture_layer.h:74-75;
    //         cc/layers/picture_layer.cc:238-258.
    fn DropRecordingSourceContentIfInvalid(&self, frame: i32, c: &LayerContext<'_>) {
        let size = self.GetRecordingSourceForTesting(c).size();
        let bounds = *self.base_.bounds(c);
        debug_assert!(
            *self
                .update_source_frame_number_
                .Read(&self.base_.Synchronization(c))
                != frame
                || bounds == size
        );
        if *self
            .update_source_frame_number_
            .Read(&self.base_.Synchronization(c))
            != frame
            && size != bounds
        {
            self.GetRecordingSourceForTestingMutable(c).SetEmptyBounds();
        }
    }
    // Source: cc/layers/picture_layer.h:77;
    //         cc/layers/picture_layer.cc:260-262.
    fn GetDisplayItemList(
        &self,
        c: &LayerContext<'_>,
    ) -> Option<LiveFieldRead<RecordingRead<'_>, DisplayItemList>> {
        let recording = self.GetRecordingSourceForTesting(c);
        if recording.display_list().is_none() {
            return None;
        }
        Some(LiveFieldRead::new(recording, |r| r.display_list().unwrap()))
    }
}
impl PictureLayer {
    // Source: cc/layers/picture_layer.h:37-38;
    //         cc/layers/picture_layer.cc:38-41.
    pub(crate) fn CreateLayerImpl<L>(
        &self,
        tree: &mut dyn crate::commit::layer_impl_factory::LayerImplFactory<L>,
    ) -> Box<L> {
        tree.CreatePictureLayer(self.base_.id())
    }
    // Source: cc/layers/picture_layer.h:64-66;
    //         cc/layers/picture_layer.cc:43-74.
    pub(crate) fn PushDirtyPropertiesTo<T: PictureLayerImplTarget>(
        &self,
        target: &mut T,
        dirty: u8,
        commit: &mut CommitState<MainFamily>,
        c: &mut LayerContext<'_>,
        impl_tree: &mut T::ImplContext<'_>,
    ) {
        self.base_
            .PushDirtyPropertiesTo(target, dirty, commit, c, impl_tree);
        if dirty & Layer::kChangedGeneralProperty != 0 {
            let _trace = c.Services().BeginPushPropertiesTrace();
            self.DropRecordingSourceContentIfInvalid(impl_tree.source_frame_number(), c);
            if commit
                .layer_update_rects
                .get(&self.base_.id())
                .is_some_and(|rect| !rect.IsEmpty())
            {
                target.set_has_non_animated_image_update_rect();
            }
            target.set_gpu_raster_max_texture_size(commit.device_viewport_rect.size(), impl_tree);
            target.SetIsBackdropFilterMask(self.is_backdrop_filter_mask(), impl_tree);
            let source = self.CreateRasterSource(c);
            let invalidation = Region::MoveFrom(
                self.last_updated_invalidation_
                    .Write(&self.base_.Synchronization(c))
                    .as_mut()
                    .unwrap(),
            );
            target.StageNewRasterSourceForCommit(source, invalidation);
            commit
                .picture_layer_ids_with_new_raster_source
                .insert(self.base_.id());
            target.set_should_batch_updated_tiles();
        }
        debug_assert!(self
            .last_updated_invalidation_
            .Read(&self.base_.Synchronization(c))
            .as_ref()
            .unwrap()
            .IsEmpty());
    }
}
impl LayerObject for PictureLayer {
    fn base(&self) -> &Layer {
        &self.base_
    }
    fn AsPictureLayer(&self) -> Option<&PictureLayer> {
        Some(self)
    }
    fn ShutdownLayer(&self, c: &mut LayerContext<'_>) {
        self.DestroyMembers(c);
        self.base_.Shutdown(c);
    }
    fn DerivedLayer(&self) -> super::layer::DerivedLayerRef<'_> {
        super::layer::DerivedLayerRef::Picture(self)
    }
    // Source: cc/layers/picture_layer.h:39;
    //         cc/layers/picture_layer.cc:80-92.
    fn SetLayerTreeHost(
        &self,
        allocation: &crate::cc::layers::layer::LayerBorrow,
        host: Option<MainLayerHostId>,
        c: &mut LayerContext<'_>,
    ) {
        LayerObject::SetLayerTreeHost(&self.base_, allocation, host, c);
        let Some(host) = host else {
            return;
        };
        self.GetRecordingSourceForTestingMutable(c)
            .SetSlowdownRasterScaleFactor(
                c.Host(host).GetDebugState().slow_down_raster_scale_factor,
            );
        *self
            .update_source_frame_number_
            .Write(&self.base_.Synchronization(c)) = -1;
    }
    // Source: cc/layers/picture_layer.h:40;
    //         cc/layers/picture_layer.cc:94-98.
    fn SetNeedsDisplayRect(&self, rect: &Rect, c: &mut LayerContext<'_>) {
        debug_assert!(self.base_.IsPropertyChangeAllowed(c));
        self.GetRecordingSourceForTestingMutable(c)
            .SetNeedsDisplayRect(*rect);
        self.base_.SetNeedsDisplayRect(self, rect, c);
    }
    // Source: cc/layers/picture_layer.h:41;
    //         cc/layers/picture_layer.cc:109-114.
    fn RequiresSetNeedsDisplayOnHdrHeadroomChange(&self, c: &LayerContext<'_>) -> bool {
        if let Some(list) = self.GetDisplayItemList(c) {
            return list.content_color_usage() == ContentColorUsage::kHDR;
        }
        false
    }
    // Source: cc/layers/picture_layer.h:43;
    //         cc/layers/picture_layer.cc:116-150.
    fn Update(&self, c: &mut LayerContext<'_>) -> bool {
        // Per-layer attribution of LayerTreeHost::PaintContent
        // (layer_tree_host.cc:1093-1125); a span only, no work moves.
        let mut layer_trace = browser_tracing::span("layerize", "Layerize.PictureLayer.Update");
        if browser_tracing::enabled() {
            layer_trace.set("layer_id", self.base_.id() as f64);
        }
        let host = self.base_.host_id().expect("source attached host");
        *self
            .update_source_frame_number_
            .Write(&self.base_.Synchronization(c)) = c.Host(host).SourceFrameNumber();
        let mut updated = self.base_.Update(c);
        let mut recording = self.GetRecordingSourceForTestingMutable(c);
        recording.SetBackgroundColor(self.base_.SafeOpaqueBackgroundColor(c));
        recording.SetRequiresClear(
            !self.base_.contents_opaque(c)
                && !self.Client().read().unwrap().FillsBoundsCompletely(),
        );
        recording.SetCanUseRecordedBounds(c.Host(host).GetSettings().enable_hit_test_opaqueness);
        let frame = c.Host(host).SourceFrameNumber();
        let _trace = c.Services().BeginUpdateTrace(frame);
        let host_id = c.Host(host).GetId();
        let _task = c
            .Services()
            .BeginUpdateLayerTask(self.base_.id(), host_id);
        debug_assert!(self.client_.read().unwrap().is_some());
        let size = *self.base_.bounds(c);
        let scale = c.Host(host).recording_scale_factor();
        let client = self.Client();
        let mut client = client.write().unwrap();
        let mut invalidation = self
            .last_updated_invalidation_
            .Write(&self.base_.Synchronization(c));
        updated |= recording.Update(size, scale, &mut *client, invalidation.as_mut().unwrap(), c);
        layer_trace.set("updated", updated as u8 as f64);
        if !updated {
            return false;
        }
        self.base_
            .SetNeedsPushProperties(Layer::kChangedGeneralProperty, c);
        self.base_.IncreasePaintCount(c);
        true
    }
    // Source: cc/layers/picture_layer.h:42;
    //         cc/layers/picture_layer.cc:152-172.
    fn GetPicture(&self, c: &mut LayerContext<'_>) -> Option<Arc<Picture>> {
        if !self.base_.draws_content(c) || self.base_.bounds(c).IsEmpty() {
            return None;
        }
        let list = self.Client().write().unwrap().PaintContentsToDisplayList(c);
        let mut recorder = c.Services().CreatePictureRecorder();
        let size = *self.base_.bounds(c);
        recorder.BeginRecording(size.width(), size.height());
        recorder.Clear(Color4f::default());
        let mut scrolls = crate::adapter::prioritized_tile::ScrollOffsetMap::new();
        let trees = c.Host(self.base_.host_id().unwrap()).property_trees();
        for element in list
            .as_ref()
            .expect("source display_list->raster_inducing_scrolls()")
            .raster_inducing_scrolls()
            .keys()
            .copied()
        {
            scrolls.insert(
                element,
                trees
                    .scroll_tree()
                    .current_scroll_offset(element, trees.state()),
            );
        }
        list.as_ref()
            .expect("source display_list->Raster()")
            .Raster(&mut recorder, Some(&scrolls));
        Some(recorder.FinishRecordingAsPicture())
    }
    // Source: cc/layers/picture_layer.h:68;
    //         cc/layers/picture_layer.cc:179-181.
    fn HasDrawableContent(&self, c: &LayerContext<'_>) -> bool {
        self.client_.read().unwrap().is_some() && self.base_.HasDrawableContent(c)
    }
    // Source: cc/layers/picture_layer.h:44;
    //         cc/layers/picture_layer.cc:192-194.
    fn RunMicroBenchmark(&self, benchmark: &mut MicroBenchmark, _c: &mut LayerContext<'_>) {
        benchmark.0.RunOnPictureLayer(self);
    }
    // Source: cc/layers/picture_layer.h:45-46;
    //         cc/layers/picture_layer.cc:196-236.
    fn CaptureContent(
        &self,
        rect: &Rect,
        content: &mut Vec<NodeInfo>,
        c: &mut LayerContext<'_>,
    ) {
        if !self.base_.draws_content(c) {
            return;
        }
        let Some(list) = self.GetDisplayItemList(c) else {
            return;
        };
        if self.base_.transform_tree_index(c) == kInvalidPropertyNodeId {
            return;
        }
        let mut inverse = Transform::<SkRegion>::default();
        if !PropertyTreeTransform::GetInverse(&self.base_.ScreenSpaceTransform(c), &mut inverse) {
            return;
        }
        let mut transformed = MathUtil::ProjectEnclosingClippedRect(&inverse, *rect);
        let bounds = *self.base_.bounds(c);
        transformed.Intersect(Rect::new(0, 0, bounds.width(), bounds.height()));
        if transformed.IsEmpty() {
            return;
        }
        list.CaptureContent(transformed, content);
        let host = self.base_.host_id().unwrap();
        if let Some(outer) = c
            .Host(host)
            .LayerByElementId(c.Host(host).OuterViewportScrollElementId())
        {
            if self.base_.transform_tree_index(c)
                == outer.WithSourceRef(c, |object, c| object.base().transform_tree_index(c))
            {
                return;
            }
            let mut inverse_outer = Transform::<SkRegion>::default();
            if !PropertyTreeTransform::GetInverse(
                &outer.WithSourceRef(c, |object, c| object.base().ScreenSpaceTransform(c)),
                &mut inverse_outer,
            ) {
                return;
            }
            let mut combined = self.base_.ScreenSpaceTransform(c);
            PropertyTreeTransform::MultiplyAssign(&mut combined, &inverse_outer);
            for node in content {
                node.visual_rect =
                    MathUtil::ProjectEnclosingClippedRect(&combined, node.visual_rect);
            }
        }
    }
}

