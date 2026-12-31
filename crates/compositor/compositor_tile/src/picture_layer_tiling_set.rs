// Translation status: complete
// Copyright 2012 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/tiles/picture_layer_tiling_set.h:5-28
// Source: cc/tiles/picture_layer_tiling_set.cc:5-24
use compositor_tree::geometry::Rect;
use crate::tiling_engine::{
    FrameVisibleRect, IPictureLayerTilingEngine, ITilingPriorityGeometryEngine,
    PictureLayerTilingInit, PictureLayerTilingSetInit, TilingPriorityInput,
    kMaxSoonBorderDistanceInScreenPixels,
};
use std::rc::Rc;
use std::ops::Deref;

// Source: cc/tiles/picture_layer_tiling_set.h:31-41
#[derive(Clone, Copy)]
pub enum TilingRangeType {
    HIGHER_THAN_HIGH_RES,
    HIGH_RES,
    LOWER_THAN_HIGH_RES,
}
#[derive(Clone, Copy)]
pub struct TilingRange {
    pub start: usize,
    pub end: usize,
}
impl TilingRange {
    fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}
// Source: cc/tiles/picture_layer_tiling_set.cc:34-43
fn LargerRatio(float1: f32, float2: f32) -> f32 {
    debug_assert!(float1 > 0.0);
    debug_assert!(float2 > 0.0);
    if float1 > float2 {
        float1 / float2
    } else {
        float2 / float1
    }
}
// Source: cc/tiles/picture_layer_tiling_set.h:162-182
#[derive(Default)]
struct StateSinceLastTilePriorityUpdate {
    invalidated: bool,
    added_tilings: bool,
    tiling_needs_update: bool,
}
struct AutoClear<'a> {
    state_to_clear_: &'a mut StateSinceLastTilePriorityUpdate,
}
impl<'a> AutoClear<'a> {
    fn new(state: &'a mut StateSinceLastTilePriorityUpdate) -> Self {
        Self {
            state_to_clear_: state,
        }
    }
}
impl Deref for AutoClear<'_> {
    type Target = StateSinceLastTilePriorityUpdate;
    fn deref(&self) -> &Self::Target {
        self.state_to_clear_
    }
}
impl Drop for AutoClear<'_> {
    fn drop(&mut self) {
        *self.state_to_clear_ = StateSinceLastTilePriorityUpdate::default();
    }
}

// Source: cc/tiles/picture_layer_tiling_set.h:199-200
// Source: cc/tiles/picture_layer_tiling_set.cc:366-397
// Rust borrow split: receives the actual resident history/state fields rather
// than borrowing the entire owner while AutoClear holds the state field.
fn TilingsNeedUpdate(
    num_tilings: usize,
    visible_rect_history: &[FrameVisibleRect],
    state_since_last_tile_priority_update: &StateSinceLastTilePriorityUpdate,
    visible_rect_in_layer_space: &Rect,
    current_frame_time_in_seconds: f64,
) -> bool {
    if num_tilings == 0 {
        return false;
    }
    if visible_rect_history.is_empty() {
        return true;
    }
    if state_since_last_tile_priority_update.added_tilings {
        return true;
    }
    let last_frame = visible_rect_history.last().unwrap();
    if current_frame_time_in_seconds != last_frame.frame_time_in_seconds {
        return true;
    }
    if *visible_rect_in_layer_space != last_frame.visible_rect_in_layer_space {
        return true;
    }
    if state_since_last_tile_priority_update.tiling_needs_update {
        return true;
    }
    false
}
use crate::{
    picture_layer_tiling::PictureLayerTiling,
    picture_layer_tiling_types::{
        PendingInvalidationId, PictureLayerTileDestroyer, PictureLayerTilingClientId,
        PictureLayerTilingContext, PictureLayerTilingQueries,
        },
    prioritized_tile::PrioritizedTile,
    tile::{CreateInfo, Tile},
    tile_priority::TileResolution,
    tile_types::{PictureLayerTilingId, TileId, TileManagerId},
    tiling_set_coverage_iterator::TilingSetCoverageIterator,
    PictureLayerTilingSetId, WhichTree,
};
use crate::occlusion::Occlusion;
#[cfg(debug_assertions)]
use compositor_tree::geometry::AxisTransform2d;
use compositor_tree::{property_types::PropertyTrace, region::Region};
use std::sync::Arc;

// Same-package identity allocation, equivalent to obtaining a new allocation's
// non-owning pointer identity. It implements no tiling/client/platform policy.
pub trait PictureLayerTilingSetContext:
    PictureLayerTilingQueries + PictureLayerTileDestroyer
{
    fn CalculateTileSizeForClient(
        &mut self,
        id: PictureLayerTilingClientId,
        bounds: compositor_tree::geometry::Size,
    ) -> compositor_tree::geometry::Size;
    fn CreateTileForClient(
        &mut self,
        client: PictureLayerTilingClientId,
        info: &CreateInfo<crate::tile_types::RasterTransform>,
        all_tiles_done: &mut bool,
    ) -> Option<Box<Tile>>;
    fn IsCCSlimmingEnabled(&self) -> bool;
    fn AllocateTilingId(&mut self) -> PictureLayerTilingId;
}
// Rust borrow mapping for the synchronous source client->CreateTile reentry:
// PictureLayerImpl.cc:855-878 modifies this exact Set bool while the selected
// child tiling is executing. The facade lends that resident field independently
// of tilings_; it never retains/re-enters/locks/copies the owning Set.
struct SetTilingContext<'a> {
    external: &'a mut dyn PictureLayerTilingSetContext,
    all_tiles_done: &'a mut bool,
}
impl PictureLayerTilingQueries for SetTilingContext<'_> {
    fn WithClient(
        &self,
        id: PictureLayerTilingClientId,
        callback: &mut dyn FnMut(&dyn crate::picture_layer_tiling::PictureLayerTilingClient),
    ) {
        self.external.WithClient(id, callback)
    }
    fn PaintWorkletRecordsForClient(
        &self,
        id: PictureLayerTilingClientId,
    ) -> &crate::tile_types::PaintWorkletRecordMap {
        self.external.PaintWorkletRecordsForClient(id)
    }
    fn TilingById(&self, id: PictureLayerTilingId) -> &PictureLayerTiling {
        self.external.TilingById(id)
    }
    fn IsClientOnActiveOrPendingTree(&self, id: PictureLayerTilingClientId) -> bool {
        self.external.IsClientOnActiveOrPendingTree(id)
    }
    fn TilingStateForClientAndScale(
        &self,
        id: PictureLayerTilingClientId,
        scale: f32,
    ) -> Option<&crate::picture_layer_tiling::PictureLayerTilingState> {
        self.external.TilingStateForClientAndScale(id, scale)
    }
    fn PendingInvalidationById(&self, id: PendingInvalidationId) -> &Region {
        self.external.PendingInvalidationById(id)
    }
}
impl PictureLayerTileDestroyer for SetTilingContext<'_> {
    fn RebindTileWithManager(&mut self, old: TileId, new: TileId) {
        self.external.RebindTileWithManager(old, new)
    }
    fn DestroyTileWithManager(
        &mut self,
        id: TileManagerId,
        tile: &mut Tile,
        tiling: &crate::picture_layer_tiling::PictureLayerTilingState,
    ) {
        self.external.DestroyTileWithManager(id, tile, tiling);
    }
}
impl PictureLayerTilingContext for SetTilingContext<'_> {
    fn CalculateTileSizeForClient(
        &mut self,
        id: PictureLayerTilingClientId,
        bounds: compositor_tree::geometry::Size,
    ) -> compositor_tree::geometry::Size {
        self.external.CalculateTileSizeForClient(id, bounds)
    }
    fn CreateTileForClient(
        &mut self,
        id: PictureLayerTilingClientId,
        info: &CreateInfo<crate::tile_types::RasterTransform>,
    ) -> Option<Box<Tile>> {
        self.external
            .CreateTileForClient(id, info, self.all_tiles_done)
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.external.IsCCSlimmingEnabled()
    }
}
// Source: cc/tiles/picture_layer_tiling_set.cc:26-32
struct LargestToSmallestScaleFunctor;
impl LargestToSmallestScaleFunctor {
    fn compare(
        left: &PictureLayerTiling,
        right: &PictureLayerTiling,
    ) -> bool {
        left.contents_scale_key() > right.contents_scale_key()
    }
}
// Source: cc/tiles/picture_layer_tiling_set.h:29-30,210-233
// The canonical set owns every tiling Box. IDs only name these residents; no
// external service owns the collection or copies its mutable metadata.
// Reverse member declaration preserves native member destruction order.
pub struct PictureLayerTilingSet {
    engine: Rc<dyn IPictureLayerTilingEngine>,
    geometry: Rc<dyn ITilingPriorityGeometryEngine>,
    raster_source_: Option<Arc<crate::tile_types::RasterSource>>,
    state_since_last_tile_priority_update_: StateSinceLastTilePriorityUpdate,
    visible_rect_history_: Vec<FrameVisibleRect>,
    max_preraster_distance_: f32,
    client_: PictureLayerTilingClientId,
    tree_: WhichTree,
    skewport_extrapolation_limit_in_screen_pixels_: i32,
    skewport_target_time_in_seconds_: f32,
    tiling_interest_area_padding_: i32,
    all_tiles_done_: bool,
    tilings_: Vec<Box<PictureLayerTiling>>,
    identity_: PictureLayerTilingSetId,
}
impl PictureLayerTilingSet {
    // Source: cc/tiles/picture_layer_tiling_set.h:43-54
    // Source: cc/tiles/picture_layer_tiling_set.cc:45-57
    pub fn new(
        init: PictureLayerTilingSetInit,
        engine: Rc<dyn IPictureLayerTilingEngine>,
        geometry: Rc<dyn ITilingPriorityGeometryEngine>,
    ) -> Self {
        let PictureLayerTilingSetInit {
            identity, tree, client, tiling_interest_area_padding,
            skewport_target_time_in_seconds, skewport_extrapolation_limit_in_screen_pixels,
            max_preraster_distance,
        } = init;
        Self {
            engine,
            geometry,
            raster_source_: None,
            state_since_last_tile_priority_update_: StateSinceLastTilePriorityUpdate::default(),
            visible_rect_history_: Vec::new(),
            max_preraster_distance_: max_preraster_distance,
            client_: client,
            tree_: tree,
            skewport_extrapolation_limit_in_screen_pixels_:
                skewport_extrapolation_limit_in_screen_pixels,
            skewport_target_time_in_seconds_: skewport_target_time_in_seconds,
            tiling_interest_area_padding_: tiling_interest_area_padding,
            all_tiles_done_: true,
            tilings_: Vec::new(),
            identity_: identity,
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:52
    // Source: cc/tiles/picture_layer_tiling_set.cc:74
    // Native member destruction needs a live canonical TileManager. Explicit
    // context is its Rust borrow mapping; Drop checks this release happened.
    pub fn Destroy(&mut self, context: &mut dyn PictureLayerTileDestroyer) {
        self.raster_source_ = None;
        drop(std::mem::take(&mut self.visible_rect_history_));
        Self::DestroyTilings(&mut self.tilings_, context);
    }
    // Source: cc/tiles/picture_layer_tiling_set.cc:74,340-343
    // Borrow mapping of native unique_ptr member destruction/clear.
    fn DestroyTilings(
        tilings: &mut Vec<Box<PictureLayerTiling>>,
        context: &mut dyn PictureLayerTileDestroyer,
    ) {
        // The native vector destructor/clear releases unique_ptrs backwards.
        while let Some(mut tiling) = tilings.pop() {
            tiling.Destroy(context);
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:56,81-93
    pub fn identity(&self) -> PictureLayerTilingSetId {
        self.identity_
    }
    pub fn client(&self) -> PictureLayerTilingClientId {
        self.client_
    }
    pub fn num_tilings(&self) -> usize {
        self.tilings_.len()
    }
    pub fn all_tiles_done(&self) -> bool {
        self.all_tiles_done_
    }
    pub fn set_all_tiles_done(&mut self, done: bool) {
        self.all_tiles_done_ = done;
    }
    pub fn tiling_at(&self, index: usize) -> &PictureLayerTiling {
        &self.tilings_[index]
    }
    pub fn tiling_at_mut(&mut self, index: usize) -> &mut PictureLayerTiling {
        &mut self.tilings_[index]
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:89-92,210
    // Call-scoped native tiling_at traversal, lending the actual Box slice.
    pub fn TilingsMutable(&mut self) -> std::slice::IterMut<'_, Box<PictureLayerTiling>> {
        self.tilings_.iter_mut()
    }
    pub fn tree(&self) -> WhichTree {
        self.tree_
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:192-195
    // Source: cc/tiles/picture_layer_tiling_set.cc:76-119
    // The native const pending-set parameter still mutates its unique_ptr
    // pointees; Rust makes that actual donor ownership mutation explicit.
    fn CopyTilingsAndPropertiesFromPendingTwin(
        &mut self,
        pending_twin_set: &mut Self,
        _raster_source: Arc<crate::tile_types::RasterSource>,
        layer_invalidation: &Region,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        if pending_twin_set.tilings_.is_empty() {
            self.RemoveAllTilings(context);
            return;
        }
        let mut tiling_sort_required = false;
        for pending_twin_tiling in &mut pending_twin_set.tilings_ {
            let raster_transform = pending_twin_tiling.raster_transform();
            let can_use_lcd_text = pending_twin_tiling.can_use_lcd_text();
            let mut this_tiling =
                self.FindTilingWithScaleKey(pending_twin_tiling.contents_scale_key());
            if let Some(id) = this_tiling {
                let tiling = self.TilingById(id);
                if tiling.raster_transform() != raster_transform
                    || tiling.can_use_lcd_text() != can_use_lcd_text
                {
                    self.Remove(id, context);
                    this_tiling = None;
                }
            }
            if this_tiling.is_none() {
                this_tiling = Some(self.AppendTiling(
                    raster_transform,
                    Arc::clone(self.raster_source_.as_ref().expect("active raster source")),
                    can_use_lcd_text,
                    context,
                ));
                tiling_sort_required = true;
            }
            let identity = this_tiling.unwrap();
            let this_tiling = self
                .tilings_
                .iter_mut()
                .find(|tiling| tiling.identity() == identity)
                .expect("native selected resident tiling");
            this_tiling.TakeTilesAndPropertiesFrom(
                &*self.engine,
                pending_twin_tiling,
                layer_invalidation,
                &mut SetTilingContext {
                    external: context,
                    all_tiles_done: &mut self.all_tiles_done_,
                },
            );
            let done = this_tiling.all_tiles_done();
            self.all_tiles_done_ &= done;
        }
        if tiling_sort_required {
            self.SortTilings();
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.cc:115-118,274
    // Share the same native sort expression; only the Box positions move.
    fn SortTilings(&mut self) {
        self.tilings_.sort_unstable_by(|left, right| {
            if LargestToSmallestScaleFunctor::compare(left, right) {
                std::cmp::Ordering::Less
            } else if LargestToSmallestScaleFunctor::compare(right, left) {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        });
    }
    pub fn TilingById(&self, id: PictureLayerTilingId) -> &PictureLayerTiling {
        self.TilingByIdIfPresent(id)
            .expect("resident tiling identity")
    }
    pub fn TilingByIdIfPresent(&self, id: PictureLayerTilingId) -> Option<&PictureLayerTiling> {
        self.tilings_
            .iter()
            .find(|tiling| tiling.identity() == id)
            .map(Box::as_ref)
    }
    pub fn TilingByIdMut(&mut self, id: PictureLayerTilingId) -> &mut PictureLayerTiling {
        self.tilings_
            .iter_mut()
            .find(|tiling| tiling.identity() == id)
            .expect("resident tiling identity")
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:60-66
    // Source: cc/tiles/picture_layer_tiling_set.cc:121-159
    pub fn UpdateTilingsToCurrentRasterSourceForActivation(
        &mut self,
        raster_source: Arc<crate::tile_types::RasterSource>,
        pending_twin_set: &mut Self,
        layer_invalidation: &Region,
        minimum_contents_scale: f32,
        maximum_contents_scale: f32,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        self.RemoveTilingsBelowScaleKey(minimum_contents_scale, context);
        self.RemoveTilingsAboveScaleKey(maximum_contents_scale, context);
        self.raster_source_ = Some(Arc::clone(&raster_source));
        self.CopyTilingsAndPropertiesFromPendingTwin(
            pending_twin_set,
            Arc::clone(&raster_source),
            layer_invalidation,
            context,
        );
        for tiling in &mut self.tilings_ {
            if pending_twin_set
                .FindTilingWithScaleKey(tiling.contents_scale_key())
                .is_some()
            {
                continue;
            }
            tiling.SetRasterSourceAndResize(
                Arc::clone(&raster_source),
                &mut SetTilingContext {
                    external: &mut PendingTwinSetContext {
                        external: context,
                        pending: pending_twin_set,
                    },
                    all_tiles_done: &mut self.all_tiles_done_,
                },
            );
            tiling.Invalidate(
                layer_invalidation,
                &mut SetTilingContext {
                    external: &mut PendingTwinSetContext {
                        external: context,
                        pending: pending_twin_set,
                    },
                    all_tiles_done: &mut self.all_tiles_done_,
                },
            );
            self.state_since_last_tile_priority_update_.invalidated = true;
            tiling.CreateMissingTilesInLiveTilesRect(&mut SetTilingContext {
                external: &mut PendingTwinSetContext {
                    external: context,
                    pending: pending_twin_set,
                },
                all_tiles_done: &mut self.all_tiles_done_,
            });
            tiling.set_resolution(TileResolution::NON_IDEAL_RESOLUTION);
            self.all_tiles_done_ &= tiling.all_tiles_done();
        }
        self.VerifyTilings(Some(pending_twin_set), context);
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:68-73
    // Source: cc/tiles/picture_layer_tiling_set.cc:161-199
    pub fn UpdateTilingsToCurrentRasterSourceForCommit(
        &mut self,
        raster_source: Arc<crate::tile_types::RasterSource>,
        layer_invalidation: &Region,
        minimum_contents_scale: f32,
        maximum_contents_scale: f32,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        self.RemoveTilingsBelowScaleKey(minimum_contents_scale, context);
        self.RemoveTilingsAboveScaleKey(maximum_contents_scale, context);
        self.raster_source_ = Some(Arc::clone(&raster_source));
        self.all_tiles_done_ = true;
        for tiling in &mut self.tilings_ {
            debug_assert!(self.tree_ != WhichTree::PENDING_TREE || !tiling.has_tiles());
            self.state_since_last_tile_priority_update_
                .tiling_needs_update |= tiling.SetRasterSourceAndResize(
                Arc::clone(&raster_source),
                &mut SetTilingContext {
                    external: context,
                    all_tiles_done: &mut self.all_tiles_done_,
                },
            );
            self.state_since_last_tile_priority_update_.invalidated = true;
            if self.tree_ == WhichTree::ACTIVE_TREE {
                tiling.Invalidate(
                    layer_invalidation,
                    &mut SetTilingContext {
                        external: context,
                        all_tiles_done: &mut self.all_tiles_done_,
                    },
                );
            }
            tiling.CreateMissingTilesInLiveTilesRect(&mut SetTilingContext {
                external: context,
                all_tiles_done: &mut self.all_tiles_done_,
            });
            self.all_tiles_done_ &= tiling.all_tiles_done();
        }
        self.VerifyTilings(None, context);
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:75-76
    // Source: cc/tiles/picture_layer_tiling_set.cc:201-209
    pub fn Invalidate(
        &mut self,
        layer_invalidation: &Region,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        self.all_tiles_done_ = true;
        for tiling in &mut self.tilings_ {
            tiling.Invalidate(
                layer_invalidation,
                &mut SetTilingContext {
                    external: context,
                    all_tiles_done: &mut self.all_tiles_done_,
                },
            );
            tiling.CreateMissingTilesInLiveTilesRect(&mut SetTilingContext {
                external: context,
                all_tiles_done: &mut self.all_tiles_done_,
            });
            self.all_tiles_done_ &= tiling.all_tiles_done();
        }
        self.state_since_last_tile_priority_update_.invalidated = true;
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:197
    // Source: cc/tiles/picture_layer_tiling_set.cc:211-237
    fn VerifyTilings(
        &self,
        pending_twin_set: Option<&Self>,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        #[cfg(not(debug_assertions))]
        let _ = (pending_twin_set, context);
        #[cfg(debug_assertions)]
        {
            for tiling in &self.tilings_ {
                let rect = tiling.tiling_rect();
                let expected = context.CalculateTileSizeForClient(
                    self.client_,
                    compositor_tree::geometry::Size::new(rect.width(), rect.height()),
                );
                debug_assert_eq!(
                    tiling.tile_size(),
                    expected,
                    "tile_size: {:?} tiling_size: {} CalculateTileSize: {:?}",
                    tiling.tile_size(),
                    rect.ToString(),
                    context.CalculateTileSizeForClient(
                        self.client_,
                        compositor_tree::geometry::Size::new(rect.width(), rect.height())
                    )
                );
            }
            if !self.tilings_.is_empty() {
                debug_assert!(self.NumHighResTilings() <= 1);
                if let Some(pending_twin_set) = pending_twin_set {
                    debug_assert_eq!(
                        self.NumHighResTilings(),
                        1,
                        " num tilings on active: {} num tilings on pending: {} num high res on pending: {} are on active tree: {}",
                        self.tilings_.len(),
                        pending_twin_set.tilings_.len(),
                        pending_twin_set.NumHighResTilings(),
                        self.tree_ == WhichTree::ACTIVE_TREE
                    );
                }
            }
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:58
    // Source: cc/tiles/picture_layer_tiling_set.cc:241-245
    pub fn RemoveNonIdealTilings(&mut self, context: &mut dyn PictureLayerTilingSetContext) {
        self.EraseTilingsIf(
            |tiling| tiling.resolution() == TileResolution::NON_IDEAL_RESOLUTION,
            context,
        );
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:106
    // Source: cc/tiles/picture_layer_tiling_set.cc:247-250
    pub fn MarkAllTilingsNonIdeal(&mut self) {
        for tiling in &mut self.tilings_ {
            tiling.set_resolution(TileResolution::NON_IDEAL_RESOLUTION);
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:78-80
    // Source: cc/tiles/picture_layer_tiling_set.cc:252-276
    pub fn AddTiling(
        &mut self,
        raster_transform: &crate::tile_types::RasterTransform,
        raster_source: Arc<crate::tile_types::RasterSource>,
        can_use_lcd_text: bool,
        context: &mut dyn PictureLayerTilingSetContext,
    ) -> PictureLayerTilingId {
        if self.raster_source_.is_none() {
            self.raster_source_ = Some(Arc::clone(&raster_source));
        }
        #[cfg(debug_assertions)]
        {
            for tiling in &self.tilings_ {
                let scale = raster_transform.scale();
                debug_assert_ne!(tiling.contents_scale_key(), scale.x().max(scale.y()));
                debug_assert!(Arc::ptr_eq(
                    tiling
                        .raster_source()
                        .as_ref()
                        .expect("tiling raster source"),
                    &raster_source
                ));
            }
        }
        let appended = self.AppendTiling(raster_transform, raster_source, can_use_lcd_text, context);
        self.SortTilings();
        appended
    }

    // Activation sorts once after transferring all pending tilings. Adding
    // a single resolution sorts immediately after this same allocation.
    fn AppendTiling(
        &mut self,
        raster_transform: &crate::tile_types::RasterTransform,
        raster_source: Arc<crate::tile_types::RasterSource>,
        can_use_lcd_text: bool,
        context: &mut dyn PictureLayerTilingSetContext,
    ) -> PictureLayerTilingId {
        let id = context.AllocateTilingId();
        let tiling = self.engine.CreateTiling(PictureLayerTilingInit {
            id,
            client: self.client_,
            tree: self.tree_,
            raster_transform,
            raster_source,
            min_preraster_distance: kMaxSoonBorderDistanceInScreenPixels,
            max_preraster_distance: self.max_preraster_distance_,
            can_use_lcd_text,
            context: &mut SetTilingContext {
                external: context,
                all_tiles_done: &mut self.all_tiles_done_,
            },
        });
        assert_eq!(tiling.identity(), id);
        self.tilings_.push(tiling);
        self.state_since_last_tile_priority_update_.added_tilings = true;
        id
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:88
    // Source: cc/tiles/picture_layer_tiling_set.cc:278-281
    pub fn NumHighResTilings(&self) -> i32 {
        self.tilings_
            .iter()
            .filter(|tiling| tiling.resolution() == TileResolution::HIGH_RESOLUTION)
            .count() as i32
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:95
    // Source: cc/tiles/picture_layer_tiling_set.cc:283-290
    pub fn FindTilingWithScaleKeyRef(&self, scale_key: f32) -> Option<&PictureLayerTiling> {
        Self::FindTilingWithScaleKeyIn(&self.tilings_, scale_key)
    }
    /// Source: cc/tiles/picture_layer_tiling_set.cc:282-289. The one source
    /// search body also accepts this owner's disjoint borrowed tilings field.
    pub fn FindTilingWithScaleKeyIn(
        tilings: &[Box<PictureLayerTiling>],
        scale_key: f32,
    ) -> Option<&PictureLayerTiling> {
        for tiling in tilings {
            if tiling.contents_scale_key() == scale_key {
                return Some(tiling);
            }
        }
        None
    }
    pub fn SplitTileNotification(&mut self) -> (&[Box<PictureLayerTiling>], &mut bool) {
        (&self.tilings_, &mut self.all_tiles_done_)
    }
    pub fn FindTilingWithScaleKey(&self, scale_key: f32) -> Option<PictureLayerTilingId> {
        self.FindTilingWithScaleKeyRef(scale_key)
            .map(|tiling| tiling.identity())
    }
    /// Mutable overload lends the selected native owning vector entry directly.
    pub fn FindTilingWithScaleKeyMutable(
        &mut self,
        scale_key: f32,
    ) -> Option<&mut PictureLayerTiling> {
        self.tilings_
            .iter_mut()
            .find(|tiling| tiling.contents_scale_key() == scale_key)
            .map(Box::as_mut)
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:96
    // Source: cc/tiles/picture_layer_tiling_set.cc:292-299
    pub fn FindTilingWithResolution(
        &self,
        resolution: TileResolution,
    ) -> Option<PictureLayerTilingId> {
        self.tilings_
            .iter()
            .find(|tiling| tiling.resolution() == resolution)
            .map(|tiling| tiling.identity())
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:98-104
    // Source: cc/tiles/picture_layer_tiling_set.cc:301-315
    pub fn FindTilingWithNearestScaleKeyRef(
        &self,
        start_scale: f32,
        snap_to_existing_tiling_ratio: f32,
    ) -> Option<&PictureLayerTiling> {
        let mut nearest_tiling = None;
        let mut nearest_ratio = snap_to_existing_tiling_ratio;
        for tiling in &self.tilings_ {
            let tiling_contents_scale = tiling.contents_scale_key();
            let ratio = LargerRatio(tiling_contents_scale, start_scale);
            if ratio <= nearest_ratio {
                nearest_tiling = Some(tiling.as_ref());
                nearest_ratio = ratio;
            }
        }
        nearest_tiling
    }
    // Safe nonowning queue-identity bridge; the unique native selection body
    // above also exposes its actual resident result directly to PictureLayerImpl.
    pub fn FindTilingWithNearestScaleKey(
        &self,
        start_scale: f32,
        ratio: f32,
    ) -> Option<PictureLayerTilingId> {
        self.FindTilingWithNearestScaleKeyRef(start_scale, ratio)
            .map(|tiling| tiling.identity())
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:116-117
    // Source: cc/tiles/picture_layer_tiling_set.cc:317-324
    pub fn RemoveTilingsBelowScaleKey(
        &mut self,
        minimum_scale_key: f32,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        self.EraseTilingsIf(
            |tiling| tiling.contents_scale_key() < minimum_scale_key,
            context,
        );
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:119-120
    // Source: cc/tiles/picture_layer_tiling_set.cc:326-333
    pub fn RemoveTilingsAboveScaleKey(
        &mut self,
        maximum_scale_key: f32,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        self.EraseTilingsIf(
            |tiling| tiling.contents_scale_key() > maximum_scale_key,
            context,
        );
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:122-123
    // Source: cc/tiles/picture_layer_tiling_set.cc:335-338
    pub fn ReleaseAllResources(&mut self, context: &mut dyn PictureLayerTilingSetContext) {
        self.RemoveAllTilings(context);
        self.raster_source_ = None;
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:125-126
    // Source: cc/tiles/picture_layer_tiling_set.cc:340-343
    pub fn RemoveAllTilings(&mut self, context: &mut dyn PictureLayerTileDestroyer) {
        Self::DestroyTilings(&mut self.tilings_, context);
        self.all_tiles_done_ = true;
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:113-114
    // Source: cc/tiles/picture_layer_tiling_set.cc:345-351
    pub fn Remove(
        &mut self,
        tiling: PictureLayerTilingId,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        let Some(iter) = self
            .tilings_
            .iter()
            .position(|resident| resident.identity() == tiling)
        else {
            return;
        };
        self.tilings_[iter].Destroy(context);
        self.tilings_.remove(iter);
    }
    // Rust ownership mapping of the native erase_if calls above. The predicate
    // reads each actual child; Destroy performs canonical release before the Box
    // leaves membership. No state or destructor algorithm moves into services.
    // Source: cc/tiles/picture_layer_tiling_set.cc:241-245,317-324,326-333
    fn EraseTilingsIf(
        &mut self,
        predicate: impl Fn(&PictureLayerTiling) -> bool,
        context: &mut dyn PictureLayerTilingSetContext,
    ) {
        self.tilings_.retain_mut(|tiling| {
            if predicate(tiling) {
                tiling.Destroy(context);
                false
            } else {
                true
            }
        });
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:128-129
    // Source: cc/tiles/picture_layer_tiling_set.cc:353-357
    pub fn RemoveAllTiles(&mut self, context: &mut dyn PictureLayerTilingSetContext) {
        for tiling in &mut self.tilings_ {
            tiling.Reset(context);
        }
        self.all_tiles_done_ = true;
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:108-111
    // Source: cc/tiles/picture_layer_tiling_set.cc:359-364
    pub fn GetMaximumContentsScale(&self) -> f32 {
        if self.tilings_.is_empty() {
            return 0.0;
        }
        self.tilings_[0].contents_scale_key()
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:131-137
    // Source: cc/tiles/picture_layer_tiling_set.cc:520-548
    pub fn UpdateTilePriorities(
        &mut self,
        visible_rect_in_layer_space: Rect,
        ideal_contents_scale: f32,
        current_frame_time_in_seconds: f64,
        occlusion_in_layer_space: &Occlusion,
        can_require_tiles_for_activation: bool,
        context: &mut dyn PictureLayerTilingSetContext,
    ) -> bool {
        let auto_clear_state = AutoClear::new(&mut self.state_since_last_tile_priority_update_);
        if !TilingsNeedUpdate(
            self.tilings_.len(),
            &self.visible_rect_history_,
            &auto_clear_state,
            &visible_rect_in_layer_space,
            current_frame_time_in_seconds,
        ) {
            return auto_clear_state.invalidated;
        }
        let mut trace =
            browser_tracing::span("compositor.tile", "Compositor.Tile.UpdatePriorityGeometry");
        let rects = self.geometry.ComputePriorityRects(TilingPriorityInput {
            visible: visible_rect_in_layer_space,
            frame_time: current_frame_time_in_seconds,
            ideal_scale: ideal_contents_scale,
            tiling_interest_area_padding: self.tiling_interest_area_padding_,
            skewport_target_time_in_seconds: self.skewport_target_time_in_seconds_,
            skewport_extrapolation_limit_in_screen_pixels: self.skewport_extrapolation_limit_in_screen_pixels_,
            history: &self.visible_rect_history_,
            raster_source: self.raster_source_.as_deref(),
        });
        // Source: cc/tiles/picture_layer_tiling_set.cc:465-518. Keep two
        // samples in the set across changes in the number of resolutions.
        let history = &mut self.visible_rect_history_;
        if rects.visible.IsEmpty() {
            history.clear();
        } else {
            debug_assert!(rects.skewport.Contains(rects.visible));
            debug_assert!(rects.soon.Contains(rects.visible));
            debug_assert!(rects.eventually.Contains(rects.skewport));
            debug_assert!(rects.eventually.Contains(rects.soon));
            let sample = FrameVisibleRect::new(rects.visible, current_frame_time_in_seconds);
            if history.len() < 2 {
                history.reserve(2 - history.len());
                history.push(sample);
            } else {
                history[0] = history[1];
                history[1] = sample;
            }
        }
        trace.set("tree", self.tree_ as u8 as f64);
        trace.set("tilings", self.tilings_.len() as f64);
        trace.set("visible_y", rects.visible.y() as f64);
        trace.set(
            "visible_height",
            rects.visible.height() as f64,
        );
        trace.set("skewport_y", rects.skewport.y() as f64);
        trace.set(
            "skewport_height",
            rects.skewport.height() as f64,
        );
        trace.set(
            "eventually_y",
            rects.eventually.y() as f64,
        );
        trace.set(
            "eventually_height",
            rects.eventually.height() as f64,
        );
        self.all_tiles_done_ = true;
        for tiling in &mut self.tilings_ {
            tiling.set_can_require_tiles_for_activation(can_require_tiles_for_activation);
            tiling.ComputeTilePriorityRects(
                &*self.engine,
                &rects.visible,
                &rects.skewport,
                &rects.soon,
                &rects.eventually,
                ideal_contents_scale,
                occlusion_in_layer_space,
                &mut SetTilingContext {
                    external: context,
                    all_tiles_done: &mut self.all_tiles_done_,
                },
            );
            self.all_tiles_done_ &= tiling.all_tiles_done();
        }
        true
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:139-140
    // Source: cc/tiles/picture_layer_tiling_set.cc:550-554
    pub fn GetAllPrioritizedTilesForTracing(
        &mut self,
        prioritized_tiles: &mut Vec<PrioritizedTile>,
        queries: &dyn PictureLayerTilingQueries,
    ) {
        for tiling in &mut self.tilings_ {
            tiling.GetAllPrioritizedTilesForTracing(prioritized_tiles, queries);
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:142-145
    // Source: cc/tiles/picture_layer_tiling_set.cc:556-562
    pub fn Cover(
        &self,
        coverage_rect: Rect,
        coverage_scale: f32,
        ideal_contents_scale: f32,
    ) -> TilingSetCoverageIterator<'_, PictureLayerTiling> {
        TilingSetCoverageIterator::new(
            &self.tilings_,
            coverage_rect,
            coverage_scale,
            ideal_contents_scale,
        )
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:147
    // Source: cc/tiles/picture_layer_tiling_set.cc:564-571
    pub fn AsValueInto(&self, state: &mut impl PropertyTrace) {
        for tiling in &self.tilings_ {
            state.BeginDictionaryUnnamed();
            tiling.AsValueInto(state);
            state.EndDictionary();
        }
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:148
    // Source: cc/tiles/picture_layer_tiling_set.cc:573-578
    pub fn GPUMemoryUsageInBytes(&self) -> usize {
        let mut amount = 0;
        for tiling in &self.tilings_ {
            amount += tiling.GPUMemoryUsageInBytes();
        }
        amount
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:150
    // Source: cc/tiles/picture_layer_tiling_set.cc:580-608
    pub fn GetTilingRange(&self, r#type: TilingRangeType) -> TilingRange {
        let tilings_size = self.tilings_.len();
        let mut high_res_range = TilingRange::new(0, 0);
        for i in 0..tilings_size {
            let tiling = &self.tilings_[i];
            if tiling.resolution() == TileResolution::HIGH_RESOLUTION {
                high_res_range = TilingRange::new(i, i + 1);
            }
        }
        let range = match r#type {
            TilingRangeType::HIGHER_THAN_HIGH_RES => TilingRange::new(0, high_res_range.start),
            TilingRangeType::HIGH_RES => high_res_range,
            TilingRangeType::LOWER_THAN_HIGH_RES => {
                TilingRange::new(high_res_range.end, tilings_size)
            }
        };
        debug_assert!(range.start <= range.end);
        range
    }
}
impl Drop for PictureLayerTilingSet {
    // Source: cc/tiles/picture_layer_tiling_set.cc:74
    fn drop(&mut self) {
        debug_assert!(
            self.tilings_.is_empty(),
            "tiling set must release canonical child tiles with a live context before destruction"
        );
    }
}
// Source: cc/tiles/picture_layer_tiling_set.h:235-237
// Source: cc/tiles/picture_layer_tiling_set.cc:610
// Namespace/guards/deleted copy operations map to Rust module and move-only Box.

// The source holds a const pending-set pointer while updating an active child.
// This is an immutable short reborrow of that same pending allocation, released
// before any subsequent pending mutation. No tiling vector is collected/copied.
struct PendingTwinSetContext<'a> {
    external: &'a mut dyn PictureLayerTilingSetContext,
    pending: &'a PictureLayerTilingSet,
}
impl PictureLayerTilingQueries for PendingTwinSetContext<'_> {
    fn WithClient(
        &self,
        id: PictureLayerTilingClientId,
        callback: &mut dyn FnMut(&dyn crate::picture_layer_tiling::PictureLayerTilingClient),
    ) {
        self.external.WithClient(id, callback)
    }
    fn PaintWorkletRecordsForClient(
        &self,
        id: PictureLayerTilingClientId,
    ) -> &crate::tile_types::PaintWorkletRecordMap {
        self.external.PaintWorkletRecordsForClient(id)
    }
    fn TilingById(&self, id: PictureLayerTilingId) -> &PictureLayerTiling {
        self.pending
            .TilingByIdIfPresent(id)
            .unwrap_or_else(|| self.external.TilingById(id))
    }
    fn IsClientOnActiveOrPendingTree(&self, id: PictureLayerTilingClientId) -> bool {
        self.external.IsClientOnActiveOrPendingTree(id)
    }
    fn TilingStateForClientAndScale(
        &self,
        id: PictureLayerTilingClientId,
        scale: f32,
    ) -> Option<&crate::picture_layer_tiling::PictureLayerTilingState> {
        if id == self.pending.client_ {
            self.pending
                .FindTilingWithScaleKeyRef(scale)
                .map(std::ops::Deref::deref)
        } else {
            self.external.TilingStateForClientAndScale(id, scale)
        }
    }
    fn PendingInvalidationById(&self, id: PendingInvalidationId) -> &Region {
        self.external.PendingInvalidationById(id)
    }
}
impl PictureLayerTileDestroyer for PendingTwinSetContext<'_> {
    fn RebindTileWithManager(&mut self, old: TileId, new: TileId) {
        self.external.RebindTileWithManager(old, new)
    }
    fn DestroyTileWithManager(
        &mut self,
        id: TileManagerId,
        tile: &mut Tile,
        tiling: &crate::picture_layer_tiling::PictureLayerTilingState,
    ) {
        self.external.DestroyTileWithManager(id, tile, tiling)
    }
}
impl PictureLayerTilingSetContext for PendingTwinSetContext<'_> {
    fn CalculateTileSizeForClient(
        &mut self,
        id: PictureLayerTilingClientId,
        bounds: compositor_tree::geometry::Size,
    ) -> compositor_tree::geometry::Size {
        self.external.CalculateTileSizeForClient(id, bounds)
    }
    fn CreateTileForClient(
        &mut self,
        id: PictureLayerTilingClientId,
        info: &CreateInfo<crate::tile_types::RasterTransform>,
        done: &mut bool,
    ) -> Option<Box<Tile>> {
        self.external.CreateTileForClient(id, info, done)
    }
    fn IsCCSlimmingEnabled(&self) -> bool {
        self.external.IsCCSlimmingEnabled()
    }
    fn AllocateTilingId(&mut self) -> PictureLayerTilingId {
        self.external.AllocateTilingId()
    }
}
