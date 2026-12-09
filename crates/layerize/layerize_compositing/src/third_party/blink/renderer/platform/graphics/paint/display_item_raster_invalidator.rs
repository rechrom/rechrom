// Copyright 2015 The Chromium Authors. BSD-style license in LICENSE.
// Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.h:1-68.
// Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:1-254.
use super::raster_invalidator::{ClientIsOldOrNew, DisplayItemClientId, RasterInvalidatorSink};
use crate::{
    commit::geometry::{Rect, RectF, ToEnclosingRect},
    commit::skia_region::SkRegion,
    runtime::paint::{GeometryMapperContext, DisplayItem, RecordedDisplayItemKind},
    third_party::blink::renderer::platform::graphics::compositing::chunk_to_layer_mapper::ChunkToLayerMapper,
};
use foundation::{IsFullPaintInvalidationReason, PaintInvalidationReason as Reason};
use std::collections::HashMap;

// The DisplayItem accessors of display_item.h:215-262, as layer-space
// integer rects.
fn enclosing(r: paint_artifact::PaintRect) -> Rect {
    ToEnclosingRect(RectF::FromXYWH(
        r.x as f32,
        r.y as f32,
        r.width as f32,
        r.height as f32,
    ))
}
pub(super) fn client_id(item: &DisplayItem) -> DisplayItemClientId {
    item.ClientId() as DisplayItemClientId
}
pub(super) fn visual_rect(item: &DisplayItem) -> Rect {
    enclosing(item.VisualRect())
}
pub(super) fn rect_known_to_be_opaque(item: &DisplayItem) -> Rect {
    enclosing(item.RectKnownToBeOpaque())
}
fn is_box_decoration_background(item: &DisplayItem) -> bool {
    item.id.r#type == paint_artifact::display_item_id::DisplayItemIdType::kBoxDecorationBackground
}
fn paint_invalidation_reason(item: &DisplayItem) -> Reason {
    item.GetPaintInvalidationReason()
        .expect("validated native DisplayItem reason")
}
/// ScrollbarDisplayItem::NeedsUpdateDisplay (scrollbar_display_item.cc:73-75),
/// `None` for any other display item type.
pub(super) fn scrollbar_needs_update_display(item: &DisplayItem) -> Option<bool> {
    (item.kind == RecordedDisplayItemKind::Scrollbar).then(|| item.NeedsUpdateDisplay())
}

// Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.h:15-65.
// Source raw ranges/iterator addresses map to borrowed resident slices and
// stable positions in those slices, without copying items or their records.
pub struct DisplayItemRasterInvalidator<'a, 's> {
    invalidator_: &'a mut RasterInvalidatorSink<'s>,
    old_display_items_: &'a [DisplayItem],
    new_display_items_: &'a [DisplayItem],
    old_image_content_revisions_: &'a [Vec<(u64, u64)>],
    new_image_content_revisions_: &'a [Vec<(u64, u64)>],
    mapper_: &'a ChunkToLayerMapper<'a>,
    old_display_items_index_: HashMap<DisplayItemClientId, Vec<usize>>,
}
impl<'a, 's> DisplayItemRasterInvalidator<'a, 's> {
    // Source: display_item_raster_invalidator.h:32-33.
    const kClientIsOld: ClientIsOldOrNew = ClientIsOldOrNew::kClientIsOld;
    const kClientIsNew: ClientIsOldOrNew = ClientIsOldOrNew::kClientIsNew;

    pub fn new(
        invalidator: &'a mut RasterInvalidatorSink<'s>,
        old: &'a [DisplayItem],
        new: &'a [DisplayItem],
        mapper: &'a ChunkToLayerMapper<'a>,
    ) -> Self {
        Self {
            invalidator_: invalidator,
            old_display_items_: old,
            new_display_items_: new,
            old_image_content_revisions_: &[],
            new_image_content_revisions_: &[],
            mapper_: mapper,
            old_display_items_index_: HashMap::new(),
        }
    }
    pub fn WithImageContentRevisions(
        mut self,
        old: &'a [Vec<(u64, u64)>],
        new: &'a [Vec<(u64, u64)>],
    ) -> Self {
        self.old_image_content_revisions_ = old;
        self.new_image_content_revisions_ = new;
        self
    }
    // Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:11-99.
    pub fn Generate(&mut self) {
        struct OldAndNewDisplayItems {
            old_visual_rect: Rect,
            new_visual_rect: Rect,
            reason: Reason,
        }
        impl Default for OldAndNewDisplayItems {
            fn default() -> Self {
                Self {
                    old_visual_rect: Rect::default(),
                    new_visual_rect: Rect::default(),
                    reason: Reason::kNone,
                }
            }
        }
        let mut clients: HashMap<DisplayItemClientId, OldAndNewDisplayItems> = HashMap::new();
        let mut matched = vec![false; self.old_display_items_.len()];
        let mut next = 0;
        let mut latest = next;
        for new_index in 0..self.new_display_items_.len() {
            let new = &self.new_display_items_[new_index];
            let old_index = self.MatchNewDisplayItemInOldChunk(new, &mut next);
            let Some(old_index) = old_index else {
                if new.DrawsContent() {
                    let value = clients.entry(client_id(new)).or_default();
                    value.new_visual_rect.Union(visual_rect(new));
                    if value.reason == Reason::kNone {
                        value.reason = if new.IsCacheable() {
                            Reason::kAppeared
                        } else {
                            Reason::kUncacheable
                        };
                    }
                }
                continue;
            };
            let old = &self.old_display_items_[old_index];
            let mut reason = paint_invalidation_reason(new);
            // A culled DrawingDisplayItem keeps its semantic id and visual
            // rect, but its PaintRecord is empty.  When the interest rect
            // moves, the matching item can therefore appear or disappear
            // without Layout assigning a client invalidation reason.  Treat
            // that record-presence transition exactly like an unmatched
            // display item; otherwise ContentLayerClientImpl may retain the
            // preceding recording and newly exposed tiles raster as clear.
            // A source tombstone means this item was moved from the cache. Its
            // subtype bytes now belong to `new`, so the deliberately-cleared
            // base draws-content bit is not a content transition.
            if reason == Reason::kNone
                && !old.IsTombstone()
                && old.DrawsContent() != new.DrawsContent()
            {
                reason = if new.DrawsContent() {
                    Reason::kAppeared
                } else {
                    Reason::kDisappeared
                };
            }
            if reason == Reason::kNone
                && self
                    .old_image_content_revisions_
                    .get(old_index)
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    != self
                        .new_image_content_revisions_
                        .get(new_index)
                        .map(Vec::as_slice)
                        .unwrap_or_default()
            {
                reason = Reason::kImage;
            }
            if !IsFullPaintInvalidationReason(reason) && old_index < latest {
                reason = Reason::kReordered;
            }
            if reason != Reason::kNone && (old.DrawsContent() || new.DrawsContent()) {
                let value = clients.entry(client_id(new)).or_default();
                if old.IsTombstone() || old.DrawsContent() {
                    value.old_visual_rect.Union(visual_rect(old));
                }
                if new.DrawsContent() {
                    value.new_visual_rect.Union(visual_rect(new));
                }
                value.reason = reason;
            }
            debug_assert!(!matched[old_index]);
            matched[old_index] = true;
            // Source: display_item_raster_invalidator.cc:74-79. A tombstone
            // means `new` was copied from the cached `old`.
            if old.IsTombstone() {
                latest = latest.max(old_index);
            }
        }
        for (i, old) in self.old_display_items_.iter().enumerate() {
            if matched[i] {
                continue;
            }
            if old.DrawsContent() || old.IsTombstone() {
                clients
                    .entry(client_id(old))
                    .or_default()
                    .old_visual_rect
                    .Union(visual_rect(old));
            }
        }
        for (id, value) in clients {
            self.GenerateRasterInvalidation(
                id,
                value.old_visual_rect,
                value.new_visual_rect,
                value.reason,
            );
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:101-133.
    #[inline(always)]
    fn MatchNewDisplayItemInOldChunk(&mut self, new: &DisplayItem, next: &mut usize) -> Option<usize> {
        if !new.IsCacheable() {
            return None;
        }
        while *next < self.old_display_items_.len() {
            let old = &self.old_display_items_[*next];
            if !old.IsCacheable() {
                *next += 1;
                continue;
            }
            if old.GetId() == new.GetId() {
                let matched = *next;
                *next += 1;
                return Some(matched);
            }
            self.old_display_items_index_
                .entry(client_id(old))
                .or_default()
                .push(*next);
            *next += 1;
        }
        let entries = self.old_display_items_index_.get(&client_id(new))?;
        for &i in entries {
            if self.old_display_items_[i].GetId() == new.GetId() {
                return Some(i);
            }
        }
        None
    }
    // Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:135-142.
    #[inline(always)]
    fn AddRasterInvalidation(
        &mut self,
        id: DisplayItemClientId,
        rect: Rect,
        reason: Reason,
        old: ClientIsOldOrNew,
    ) {
        let source_rect = rect;
        let mut mapped_rect = self.mapper_.MapVisualRect(source_rect);
        let inner_rect = self
            .mapper_
            .MapVisualRectWithoutRasterEffectOutset(source_rect);
        let mut requires_full_replay = false;
        let mut full_replay_rect = Rect::default();
        let has_rounded_clip = self.mapper_.HasRoundedClip();
        // A changed drawing can also change antialias coverage in an enclosing
        // decoration or rounded clip. Chromium invalidates the corresponding
        // display item as part of the same chunk. Preserve the same result when
        // Layout only marks the descendant.
        if !mapped_rect.IsEmpty()
            && IsFullPaintInvalidationReason(reason)
            && (has_rounded_clip || reason == Reason::kImage)
        {
            let items = if old == Self::kClientIsOld {
                self.old_display_items_
            } else {
                self.new_display_items_
            };
            let changed_index = items
                .iter()
                .position(|item| client_id(item) == id)
                .unwrap_or(items.len());
            let counterpart_items = if old == Self::kClientIsOld {
                self.new_display_items_
            } else {
                self.old_display_items_
            };
            let mut backing_rect = Rect::default();
            let mut image_decoration_rect = Rect::default();
            for item in &items[..changed_index] {
                // Cached display items are represented in the new list by a
                // tombstone whose subtype bytes have moved out. Resolve that
                // stable id against the other list before consulting drawing
                // and opacity metadata.
                let resolved = if item.IsTombstone() {
                    counterpart_items
                        .iter()
                        .find(|candidate| candidate.GetId() == item.GetId())
                        .unwrap_or(item)
                } else {
                    item
                };
                let visual_rect = visual_rect(resolved);
                if !resolved.DrawsContent() || !visual_rect.Contains(source_rect) {
                    continue;
                }
                if has_rounded_clip && !rect_known_to_be_opaque(resolved).IsEmpty() {
                    backing_rect.Union(visual_rect);
                }
                // An image decode does not invalidate its containing CSS box
                // decoration in Rechrom's flat artifact. Replaying only the
                // image can start the partial-raster clip on the decoration's
                // antialiased border. Select the nearest containing decoration
                // so the border and image are quantized in the same context.
                if reason == Reason::kImage && is_box_decoration_background(resolved) {
                    let visual_area = i64::from(visual_rect.width()) * i64::from(visual_rect.height());
                    let selected_area = i64::from(image_decoration_rect.width())
                        * i64::from(image_decoration_rect.height());
                    if image_decoration_rect.IsEmpty() || visual_area < selected_area {
                        image_decoration_rect = visual_rect;
                    }
                }
            }
            if has_rounded_clip && !backing_rect.IsEmpty() {
                // Replay and copy the complete rounded backing.  The mapped
                // descendant can already include a raster-effect outset, but
                // that outset is not a substitute for the backing's border
                // coverage (notably for fractional CSS geometry).
                let mapped_backing = self.mapper_.MapVisualRect(backing_rect);
                mapped_rect.Union(mapped_backing);
                full_replay_rect.Union(mapped_backing);
                requires_full_replay = true;
            }
            if !image_decoration_rect.IsEmpty() {
                let mapped_decoration = self.mapper_.MapVisualRect(image_decoration_rect);
                mapped_rect.Union(mapped_decoration);
                full_replay_rect.Union(mapped_decoration);
                requires_full_replay = true;
            }
            if has_rounded_clip {
                if let Some(layer_backing) = self.invalidator_.FindRoundedOpaqueBacking(inner_rect)
                {
                    // A partial-raster clip that starts on any antialiased edge of
                    // the backing can quantize that edge differently from the
                    // original full-tile raster. This applies to integral edges as
                    // well as fractional right edges, and remains true when a
                    // shadow/surface sibling overlaps the backing. The raster
                    // backend intersects this replay region with the actual dirty
                    // rect before copying from its full-context scratch target, so
                    // requesting the complete backing does not overwrite clean
                    // pixels.
                    mapped_rect.Union(layer_backing.rect);
                    full_replay_rect.Union(layer_backing.rect);
                    requires_full_replay = true;
                }
                // An asynchronously decoded image is initially rastered as
                // empty content, then repainted inside its rounded overflow
                // clip. Preserve one pixel of AA context when no decoration
                // or opaque backing supplies the edge.
                if reason == Reason::kImage && self.mapper_.NeedsRoundedClipAAOutset() {
                    let mut rounded_clip_context = inner_rect;
                    rounded_clip_context.InsetTLBR(-1, -1, -1, -1);
                    mapped_rect.Union(rounded_clip_context);
                    full_replay_rect.Union(rounded_clip_context);
                    requires_full_replay = true;
                }
            }
        }
        let rect = self.invalidator_.ClipByLayerBounds(mapped_rect);
        let inner_rect = self.invalidator_.ClipByLayerBounds(inner_rect);
        if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_TRACE_PARTIAL_RASTER").is_some()) } {
            eprintln!(
                "display-item-invalidation id={} reason={:?} old={:?} source={:?} mapped={:?} clipped={:?}",
                id, reason, old, source_rect, mapped_rect, rect
            );
        }
        if requires_full_replay {
            if full_replay_rect.IsEmpty() {
                full_replay_rect = rect;
            }
            self.invalidator_
                .AddRasterInvalidationForFullReplay(
                    rect,
                    inner_rect,
                    full_replay_rect,
                    id,
                    reason,
                    old,
                );
        } else {
            self.invalidator_
                .AddRasterInvalidation(rect, id, reason, old);
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:144-187.
    #[inline(always)]
    fn GenerateRasterInvalidation(
        &mut self,
        id: DisplayItemClientId,
        old: Rect,
        new: Rect,
        mut reason: Reason,
    ) {
        if new.IsEmpty() {
            if !old.IsEmpty() {
                self.AddRasterInvalidation(
                    id,
                    old,
                    Reason::kDisappeared,
                    Self::kClientIsOld,
                );
            }
            return;
        }
        if old.IsEmpty() {
            self.AddRasterInvalidation(id, new, Reason::kAppeared, Self::kClientIsNew);
            return;
        }
        if reason == Reason::kJustCreated {
            self.AddRasterInvalidation(
                id,
                old,
                Reason::kDisappeared,
                Self::kClientIsOld,
            );
            self.AddRasterInvalidation(id, new, Reason::kAppeared, Self::kClientIsNew);
            return;
        }
        if !IsFullPaintInvalidationReason(reason) && (old.x() != new.x() || old.y() != new.y()) {
            reason = Reason::kLayout;
        }
        if IsFullPaintInvalidationReason(reason) {
            self.GenerateFullRasterInvalidation(id, old, new, reason);
            return;
        }
        debug_assert_eq!((old.x(), old.y()), (new.x(), new.y()));
        self.GenerateIncrementalRasterInvalidation(id, old, new);
    }
    // Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:219-238.
    #[inline(always)]
    fn GenerateIncrementalRasterInvalidation(
        &mut self,
        id: DisplayItemClientId,
        old: Rect,
        new: Rect,
    ) {
        debug_assert_eq!((old.x(), old.y()), (new.x(), new.y()));
        let right = ComputeRightDelta(new, old, new);
        if !right.IsEmpty() {
            self.AddRasterInvalidation(
                id,
                right,
                Reason::kIncremental,
                Self::kClientIsNew,
            );
        }
        let bottom = ComputeBottomDelta(new, old, new);
        if !bottom.IsEmpty() {
            self.AddRasterInvalidation(
                id,
                bottom,
                Reason::kIncremental,
                Self::kClientIsNew,
            );
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:240-254.
    #[inline(always)]
    fn GenerateFullRasterInvalidation(
        &mut self,
        id: DisplayItemClientId,
        old: Rect,
        new: Rect,
        reason: Reason,
    ) {
        if !new.Contains(old) {
            self.AddRasterInvalidation(id, old, reason, Self::kClientIsNew);
            if old.Contains(new) {
                return;
            }
        }
        self.AddRasterInvalidation(id, new, reason, Self::kClientIsNew);
    }
}
// Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.cc:189-217.
fn ComputeRightDelta(location: Rect, old: Rect, new: Rect) -> Rect {
    let delta = new.width() - old.width();
    if delta > 0 {
        return Rect::FromXYWH(location.x() + old.width(), location.y(), delta, new.height());
    }
    if delta < 0 {
        return Rect::FromXYWH(location.x() + new.width(), location.y(), -delta, old.height());
    }
    Rect::default()
}
fn ComputeBottomDelta(location: Rect, old: Rect, new: Rect) -> Rect {
    let delta = new.height() - old.height();
    if delta > 0 {
        return Rect::FromXYWH(location.x(), location.y() + old.height(), new.width(), delta);
    }
    if delta < 0 {
        return Rect::FromXYWH(location.x(), location.y() + new.height(), old.width(), -delta);
    }
    Rect::default()
}

// Blink tests DisplayItemRasterInvalidator through RasterInvalidator
// (display_item_raster_invalidator_test.cc:22-71): each case commits two
// PaintArtifacts, as RasterInvalidationPaintController does, and reads the
// raster invalidations tracked by the second Generate. The real Paint values
// are used: RecordedDisplayItem, PaintChunk, PaintArtifact and property
// nodes. PaintController's move of a cached item leaves a tombstone in the
// old list (paint_controller.cc:283-286,737-820); that is modelled by
// handing the invalidator the old artifact with those items tombstoned.
#[cfg(test)]
mod tests {
    use super::super::raster_invalidator::RasterInvalidator;
    use crate::{
        commit::geometry::{Rect, Size, Vector2dF},
        runtime::paint::{PaintArtifact, PaintChunkSubset, PropertyTreeState},
        testing::{create_clip, drawing_item, geometry_mapper, raster_tracking, rect, root},
    };
    use foundation::PaintInvalidationReason as Reason;
    use paint_artifact::{
        display_item_id::{DisplayItemId, DisplayItemIdType as T},
        paint_property_tree::PropertyTreeState as ChunkState,
        PaintChunk, PaintChunkCompositorData, PaintRect, RasterEffectOutset, RecordedDisplayItem,
    };
    use std::sync::Arc;

    // kBackgroundType / kForegroundType of paint_controller_test.h:209-211.
    const BACKGROUND: T = T::kBoxDecorationBackground;
    const FOREGROUND: T = T::kDrawingPaintPhaseFirst;
    const CHUNK_CLIENT: u64 = 1000;

    fn item(client: u64, r#type: T, r: PaintRect) -> RecordedDisplayItem {
        drawing_item(client, r#type, r)
    }
    fn invalidated(mut item: RecordedDisplayItem, reason: Reason) -> RecordedDisplayItem {
        item.paint_invalidation_reason = Some(reason);
        item
    }
    fn tombstone(mut item: RecordedDisplayItem) -> RecordedDisplayItem {
        item.CreateTombstone();
        item
    }
    fn opaque(mut item: RecordedDisplayItem, r: PaintRect) -> RecordedDisplayItem {
        item.record_rect_known_to_be_opaque = r;
        item
    }

    struct Chunk {
        client: u64,
        state: ChunkState,
        outset: RasterEffectOutset,
        items: Vec<RecordedDisplayItem>,
        revisions: Vec<Vec<(u64, u64)>>,
    }
    impl Chunk {
        fn root(items: Vec<RecordedDisplayItem>) -> Self {
            Self::in_state(root(), items)
        }
        fn in_state(state: ChunkState, items: Vec<RecordedDisplayItem>) -> Self {
            Self {
                client: CHUNK_CLIENT,
                state,
                outset: RasterEffectOutset::kNone,
                items,
                revisions: Vec::new(),
            }
        }
    }

    // A committed PaintArtifact of `chunks` (PaintController::
    // CommitNewDisplayItems): each chunk spans its items and is bounded by
    // their visual rects.
    fn artifact(chunks: Vec<Chunk>) -> Arc<PaintArtifact> {
        let mut items = Vec::new();
        let mut revisions = Vec::new();
        let mut paint_chunks = Vec::new();
        for chunk in chunks {
            let begin = items.len() as u32;
            let mut bounds = PaintRect::default();
            for (index, item) in chunk.items.into_iter().enumerate() {
                bounds.union(item.visual_rect);
                revisions.push(chunk.revisions.get(index).cloned().unwrap_or_default());
                items.push(item);
            }
            paint_chunks.push(PaintChunk {
                compositor: Some(Box::new(PaintChunkCompositorData::new())),
                id: DisplayItemId {
                    client_id: chunk.client,
                    r#type: T::kLayerChunk,
                    fragment: 0,
                },
                is_cacheable: true,
                begin_index: begin,
                end_index: items.len() as u32,
                bounds,
                drawable_bounds: bounds,
                raster_effect_outset: chunk.outset,
                properties: chunk.state,
                ..PaintChunk::default()
            });
        }
        let mut artifact = PaintArtifact::default();
        artifact.image_content_revisions = Arc::new(revisions);
        artifact.display_items = items.into();
        artifact.chunks = paint_chunks.into();
        Arc::new(artifact)
    }

    type Tracked = Vec<(usize, Rect, Reason)>;
    type Calls = Vec<(Rect, Option<(Rect, Rect)>)>;

    /// The tracked (client, rect, reason) of the last Generate, sorted (the
    /// Blink expectations are UnorderedElementsAre).
    fn tracked(invalidator: &RasterInvalidator) -> Tracked {
        let mut result: Tracked = invalidator
            .GetTracking()
            .expect("tracking enabled")
            .Invalidations()
            .iter()
            .map(|info| (info.client_id, info.rect, info.reason))
            .collect();
        result.sort_by_key(|(client, r, _)| (*client, r.x(), r.y(), r.width(), r.height()));
        result
    }

    fn generate(
        invalidator: &mut RasterInvalidator,
        artifact: &Arc<PaintArtifact>,
        bounds: Size,
    ) -> Calls {
        let mut calls = Calls::new();
        invalidator.Generate(
            &PaintChunkSubset::from_artifact(artifact.clone()),
            Vector2dF::default(),
            bounds,
            &PropertyTreeState::default(),
            &mut |r: Rect, replay: Option<(Rect, Rect)>| calls.push((r, replay)),
        );
        calls
    }

    /// Commits `first`, then `second` with tracking. `old_after_move` is
    /// `first` as PaintController leaves it after moving the cached items of
    /// `second` out of it.
    fn two_frames(
        first: Arc<PaintArtifact>,
        old_after_move: Option<Arc<PaintArtifact>>,
        second: Arc<PaintArtifact>,
        bounds: Size,
    ) -> (Tracked, Calls) {
        let mut invalidator = RasterInvalidator::new(geometry_mapper(), raster_tracking());
        generate(&mut invalidator, &first, bounds);
        if let Some(old) = old_after_move {
            invalidator.SetOldPaintArtifact(old);
        }
        invalidator.SetTracksRasterInvalidations(true);
        let calls = generate(&mut invalidator, &second, bounds);
        (tracked(&invalidator), calls)
    }

    // The layer bounds of the Blink tests, big enough not to clip display
    // item raster invalidation rects (display_item_raster_invalidator_test.cc:53-56).
    fn big() -> Size {
        Size::new(20000, 20000)
    }

    fn r(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect::FromXYWH(x, y, width, height)
    }

    fn first_second_first(first_x: f64) -> Vec<RecordedDisplayItem> {
        vec![
            item(1, BACKGROUND, rect(first_x, 100., 300., 300.)),
            item(2, BACKGROUND, rect(100., 100., 200., 200.)),
            item(1, FOREGROUND, rect(first_x, 150., 300., 300.)),
        ]
    }

    /// The second paint of the full-invalidation cases: `first` (client 1)
    /// is invalidated with kLayout and drawn at `first_x`; `second` is cached.
    fn full_invalidation(first_x: f64) -> Tracked {
        let old = first_second_first(100.);
        let mut moved = old.clone();
        moved[1] = tombstone(moved[1].clone());
        let mut new = first_second_first(first_x);
        new[0] = invalidated(new[0].clone(), Reason::kLayout);
        new[2] = invalidated(new[2].clone(), Reason::kLayout);
        two_frames(
            artifact(vec![Chunk::root(old)]),
            Some(artifact(vec![Chunk::root(moved)])),
            artifact(vec![Chunk::root(new)]),
            big(),
        )
        .0
    }

    // Source: display_item_raster_invalidator_test.cc:73-105
    // (FullInvalidationWithoutLayoutChange).
    #[test]
    fn full_invalidation_without_layout_change() {
        assert_eq!(
            full_invalidation(100.),
            vec![(1, r(100, 100, 300, 350), Reason::kLayout)]
        );
    }

    // Source: display_item_raster_invalidator_test.cc:107-143
    // (FullInvalidationWithGeometryChange).
    #[test]
    fn full_invalidation_with_geometry_change() {
        assert_eq!(
            full_invalidation(200.),
            vec![
                (1, r(100, 100, 300, 350), Reason::kLayout),
                (1, r(200, 100, 300, 350), Reason::kLayout),
            ]
        );
    }

    // Source: display_item_raster_invalidator_test.cc:145-175 (RemoveItemInMiddle).
    #[test]
    fn remove_item_in_middle() {
        let old = vec![
            item(1, BACKGROUND, rect(100., 100., 300., 300.)),
            item(2, BACKGROUND, rect(100., 100., 200., 200.)),
            item(1, FOREGROUND, rect(100., 100., 300., 300.)),
        ];
        let mut moved = old.clone();
        moved[0] = tombstone(moved[0].clone());
        moved[2] = tombstone(moved[2].clone());
        let new = vec![
            item(1, BACKGROUND, rect(100., 100., 300., 300.)),
            item(1, FOREGROUND, rect(100., 100., 300., 300.)),
        ];
        let (result, _) = two_frames(
            artifact(vec![Chunk::root(old)]),
            Some(artifact(vec![Chunk::root(moved)])),
            artifact(vec![Chunk::root(new)]),
            big(),
        );
        assert_eq!(result, vec![(2, r(100, 100, 200, 200), Reason::kDisappeared)]);
    }

    // Source: display_item_raster_invalidator_test.cc:177-216 (SwapOrder);
    // the cached-tombstone reorder detection of
    // display_item_raster_invalidator.cc:74-79.
    #[test]
    fn swap_order() {
        let first_items = || {
            vec![
                item(1, BACKGROUND, rect(100., 100., 100., 100.)),
                item(1, FOREGROUND, rect(100., 100., 100., 100.)),
            ]
        };
        let second_items = || {
            vec![
                item(2, BACKGROUND, rect(100., 100., 50., 200.)),
                item(2, FOREGROUND, rect(100., 100., 50., 200.)),
            ]
        };
        let unaffected_items = || {
            vec![
                item(3, BACKGROUND, rect(300., 300., 10., 10.)),
                item(3, FOREGROUND, rect(300., 300., 10., 10.)),
            ]
        };
        let old: Vec<_> = [first_items(), second_items(), unaffected_items()].concat();
        let moved: Vec<_> = old.iter().cloned().map(tombstone).collect();
        let new: Vec<_> = [second_items(), first_items(), unaffected_items()].concat();
        let (result, _) = two_frames(
            artifact(vec![Chunk::root(old)]),
            Some(artifact(vec![Chunk::root(moved)])),
            artifact(vec![Chunk::root(new)]),
            big(),
        );
        assert_eq!(result, vec![(1, r(100, 100, 100, 100), Reason::kReordered)]);
    }

    /// The second paint of the SwapOrderAndInvalidate* cases: `second`
    /// (client 2) is drawn before `first` (client 1); a client with a reason
    /// is repainted, the others are moved from the cache.
    fn swap_and_invalidate(first_reason: Option<Reason>, second_reason: Option<Reason>) -> Tracked {
        let first_item = || item(1, BACKGROUND, rect(100., 100., 100., 100.));
        let second_item = || item(2, BACKGROUND, rect(100., 100., 50., 200.));
        let unaffected_item = || item(3, BACKGROUND, rect(300., 300., 10., 10.));
        let old = vec![first_item(), second_item(), unaffected_item()];
        let cached = |item: RecordedDisplayItem, reason: Option<Reason>| {
            if reason.is_some() {
                item
            } else {
                tombstone(item)
            }
        };
        let moved = vec![
            cached(first_item(), first_reason),
            cached(second_item(), second_reason),
            tombstone(unaffected_item()),
        ];
        let painted = |item: RecordedDisplayItem, reason: Option<Reason>| match reason {
            Some(reason) => invalidated(item, reason),
            None => item,
        };
        let new = vec![
            painted(second_item(), second_reason),
            painted(first_item(), first_reason),
            unaffected_item(),
        ];
        two_frames(
            artifact(vec![Chunk::root(old)]),
            Some(artifact(vec![Chunk::root(moved)])),
            artifact(vec![Chunk::root(new)]),
            big(),
        )
        .0
    }

    // Source: display_item_raster_invalidator_test.cc:218-252
    // (SwapOrderAndInvalidateFirst).
    #[test]
    fn swap_order_and_invalidate_first() {
        assert_eq!(
            swap_and_invalidate(Some(Reason::kOutline), None),
            vec![(1, r(100, 100, 100, 100), Reason::kOutline)]
        );
    }

    // Source: display_item_raster_invalidator_test.cc:254-288
    // (SwapOrderAndInvalidateSecond).
    #[test]
    fn swap_order_and_invalidate_second() {
        assert_eq!(
            swap_and_invalidate(None, Some(Reason::kOutline)),
            vec![(2, r(100, 100, 50, 200), Reason::kOutline)]
        );
    }

    // Source: display_item_raster_invalidator_test.cc:290-325
    // (SwapOrderWithIncrementalInvalidation): incremental invalidation does
    // not apply to a reordered item.
    #[test]
    fn swap_order_with_incremental_invalidation() {
        assert_eq!(
            swap_and_invalidate(Some(Reason::kIncremental), None),
            vec![(1, r(100, 100, 100, 100), Reason::kReordered)]
        );
    }

    // Source: display_item_raster_invalidator_test.cc:327-359 (NewItemInMiddle).
    #[test]
    fn new_item_in_middle() {
        let first_item = || item(1, BACKGROUND, rect(100., 100., 100., 100.));
        let second_item = || item(2, BACKGROUND, rect(100., 100., 50., 200.));
        let old = vec![first_item(), second_item()];
        let moved = vec![tombstone(first_item()), tombstone(second_item())];
        let new = vec![
            first_item(),
            item(3, BACKGROUND, rect(125., 100., 200., 50.)),
            second_item(),
        ];
        let (result, _) = two_frames(
            artifact(vec![Chunk::root(old)]),
            Some(artifact(vec![Chunk::root(moved)])),
            artifact(vec![Chunk::root(new)]),
            big(),
        );
        assert_eq!(result, vec![(3, r(125, 100, 200, 50), Reason::kAppeared)]);
    }

    // Source: display_item_raster_invalidator_test.cc:361-431 (Incremental):
    // the right and bottom deltas of display_item_raster_invalidator.cc:189-238.
    // Clients 1..=6 stand for clients[0..6].
    #[test]
    fn incremental() {
        let initial = rect(100., 100., 100., 100.);
        let visual_rects = [
            rect(100., 100., 150., 100.),
            rect(100., 100., 100., 150.),
            rect(100., 100., 150., 80.),
            rect(100., 100., 80., 150.),
            rect(100., 100., 150., 150.),
            rect(100., 100., 80., 80.),
        ];
        let old: Vec<_> = (1..=6).map(|client| item(client, BACKGROUND, initial)).collect();
        let new: Vec<_> = visual_rects
            .iter()
            .enumerate()
            .map(|(index, visual)| {
                invalidated(item(index as u64 + 1, BACKGROUND, *visual), Reason::kIncremental)
            })
            .collect();
        let (result, _) = two_frames(
            artifact(vec![Chunk::root(old)]),
            None,
            artifact(vec![Chunk::root(new)]),
            big(),
        );
        let i = Reason::kIncremental;
        assert_eq!(
            result,
            vec![
                (1, r(200, 100, 50, 100), i),
                (2, r(100, 200, 100, 50), i),
                (3, r(100, 180, 100, 20), i),
                (3, r(200, 100, 50, 80), i),
                (4, r(100, 200, 80, 50), i),
                (4, r(180, 100, 20, 100), i),
                (5, r(100, 200, 150, 50), i),
                (5, r(200, 100, 50, 150), i),
                (6, r(100, 180, 100, 20), i),
                (6, r(180, 100, 20, 100), i),
            ]
        );
    }

    // Source: display_item_raster_invalidator_test.cc:433-479
    // (AddRemoveFirstAndInvalidateSecond, its second paint).
    #[test]
    fn add_first_and_invalidate_second() {
        let old = vec![
            item(2, BACKGROUND, rect(200., 200., 50., 50.)),
            item(2, FOREGROUND, rect(200., 200., 50., 50.)),
        ];
        let l = Reason::kLayout;
        let new = vec![
            invalidated(item(1, BACKGROUND, rect(100., 100., 150., 150.)), l),
            invalidated(item(1, FOREGROUND, rect(100., 100., 150., 150.)), l),
            invalidated(item(2, BACKGROUND, rect(150., 250., 100., 100.)), l),
            invalidated(item(2, FOREGROUND, rect(150., 250., 100., 100.)), l),
        ];
        let (result, _) = two_frames(
            artifact(vec![Chunk::root(old)]),
            None,
            artifact(vec![Chunk::root(new)]),
            big(),
        );
        assert_eq!(
            result,
            vec![
                (1, r(100, 100, 150, 150), Reason::kAppeared),
                (2, r(150, 250, 100, 100), l),
                (2, r(200, 200, 50, 50), l),
            ]
        );
    }

    // display_item_raster_invalidator.cc:144-187: a kJustCreated client never
    // treats a reused client address as the old client.
    #[test]
    fn just_created_never_treats_reused_client_address_as_the_old_client() {
        let old = vec![item(11, BACKGROUND, rect(10., 20., 30., 40.))];
        let new = vec![invalidated(
            item(11, BACKGROUND, rect(50., 60., 70., 80.)),
            Reason::kJustCreated,
        )];
        let (result, calls) = two_frames(
            artifact(vec![Chunk::root(old)]),
            None,
            artifact(vec![Chunk::root(new)]),
            big(),
        );
        assert_eq!(
            result,
            vec![
                (11, r(10, 20, 30, 40), Reason::kDisappeared),
                (11, r(50, 60, 70, 80), Reason::kAppeared),
            ]
        );
        assert_eq!(calls, vec![(r(10, 20, 30, 40), None), (r(50, 60, 70, 80), None)]);
    }

    // The per-record image content revision proof (raster_invalidator.rs
    // GenerateRasterInvalidations): a retained item whose image revision
    // changed is a kImage invalidation, in both directions.
    #[test]
    fn retained_image_revision_change_stays_symmetric() {
        let visual = rect(5., 6., 20., 30.);
        let frame = |revision: u64| {
            let mut chunk = Chunk::root(vec![item(4, BACKGROUND, visual)]);
            chunk.revisions = vec![vec![(9, revision)]];
            artifact(vec![chunk])
        };
        for (old, new) in [(1, 2), (2, 1)] {
            let (result, _) = two_frames(frame(old), None, frame(new), big());
            assert_eq!(result, vec![(4, r(5, 6, 20, 30), Reason::kImage)]);
        }
    }

    // The partial-raster replay of AddRasterInvalidation above: a changed
    // drawing in a chunk under a real rounded ClipPaintPropertyNode.
    fn rounded_clip_state() -> ChunkState {
        let root = root();
        let clip = create_clip(&root.clip, &root.transform, rect(0., 0., 100., 100.), 4.);
        // The node is resident since the first commit: its creation marker is
        // cleared, as PaintArtifactCompositor::Update does after a commit.
        paint_artifact::property_cell::with_access(|access| {
            clip.lifecycle.clear_changed(access, 1)
        });
        ChunkState {
            transform: root.transform.clone(),
            clip,
            effect: root.effect.clone(),
        }
    }

    fn layer() -> Size {
        Size::new(100, 100)
    }

    fn changed_rect() -> PaintRect {
        rect(10., 20., 30., 40.)
    }

    fn backing() -> RecordedDisplayItem {
        opaque(item(7, BACKGROUND, rect(9., 19., 32., 42.)), rect(12., 23., 24., 34.))
    }

    #[test]
    fn full_invalidation_without_backing_stays_inside_rounded_clip() {
        let state = rounded_clip_state();
        let (result, calls) = two_frames(
            artifact(vec![Chunk::in_state(state.clone(), vec![item(8, FOREGROUND, changed_rect())])]),
            None,
            artifact(vec![Chunk::in_state(
                state,
                vec![invalidated(item(8, FOREGROUND, changed_rect()), Reason::kLayout)],
            )]),
            layer(),
        );
        assert_eq!(result, vec![(8, r(10, 20, 30, 40), Reason::kLayout)]);
        assert_eq!(calls, vec![(r(10, 20, 30, 40), None)]);
    }

    #[test]
    fn decoded_image_replays_rounded_clip_aa_context_without_opaque_backing() {
        let state = rounded_clip_state();
        let (result, calls) = two_frames(
            artifact(vec![Chunk::in_state(state.clone(), vec![item(8, FOREGROUND, changed_rect())])]),
            None,
            artifact(vec![Chunk::in_state(
                state,
                vec![invalidated(item(8, FOREGROUND, changed_rect()), Reason::kImage)],
            )]),
            layer(),
        );
        let context = r(9, 19, 32, 42);
        assert_eq!(result, vec![(8, context, Reason::kImage)]);
        assert_eq!(calls, vec![(context, Some((r(10, 20, 30, 40), context)))]);
    }

    #[test]
    fn decoded_image_replays_containing_box_decoration_without_rounded_clip() {
        let decoration = || item(7, BACKGROUND, rect(9., 19., 32., 42.));
        let (result, calls) = two_frames(
            artifact(vec![Chunk::root(vec![decoration(), item(8, FOREGROUND, changed_rect())])]),
            None,
            artifact(vec![Chunk::root(vec![
                decoration(),
                invalidated(item(8, FOREGROUND, changed_rect()), Reason::kImage),
            ])]),
            layer(),
        );
        let decoration = r(9, 19, 32, 42);
        assert_eq!(result, vec![(8, decoration, Reason::kImage)]);
        assert_eq!(calls, vec![(decoration, Some((r(10, 20, 30, 40), decoration)))]);
    }

    #[test]
    fn full_invalidation_replays_rounded_opaque_backing() {
        let state = rounded_clip_state();
        let (result, calls) = two_frames(
            artifact(vec![Chunk::in_state(
                state.clone(),
                vec![backing(), item(8, FOREGROUND, changed_rect())],
            )]),
            None,
            artifact(vec![Chunk::in_state(
                state,
                vec![backing(), invalidated(item(8, FOREGROUND, changed_rect()), Reason::kLayout)],
            )]),
            layer(),
        );
        let backing = r(9, 19, 32, 42);
        assert_eq!(result, vec![(8, backing, Reason::kLayout)]);
        assert_eq!(calls, vec![(backing, Some((r(10, 20, 30, 40), backing)))]);
    }

    #[test]
    fn full_invalidation_uses_smallest_cross_chunk_opaque_backing() {
        let state = rounded_clip_state();
        let backgrounds = || {
            let mut chunk = Chunk::root(vec![
                // A layer-filling background is not a local rounded backing.
                opaque(item(6, BACKGROUND, rect(0., 0., 100., 100.)), rect(0., 0., 100., 100.)),
                backing(),
            ]);
            chunk.client = CHUNK_CLIENT + 1;
            chunk
        };
        let (_, calls) = two_frames(
            artifact(vec![
                backgrounds(),
                Chunk::in_state(state.clone(), vec![item(8, FOREGROUND, changed_rect())]),
            ]),
            None,
            artifact(vec![
                backgrounds(),
                Chunk::in_state(
                    state,
                    vec![invalidated(item(8, FOREGROUND, changed_rect()), Reason::kLayout)],
                ),
            ]),
            layer(),
        );
        let backing = r(9, 19, 32, 42);
        assert_eq!(calls, vec![(backing, Some((r(10, 20, 30, 40), backing)))]);
    }

    #[test]
    fn existing_raster_outset_still_requests_rounded_backing_replay() {
        let state = rounded_clip_state();
        let chunk = |items: Vec<RecordedDisplayItem>| {
            let mut chunk = Chunk::in_state(state.clone(), items);
            chunk.outset = RasterEffectOutset::kWholePixel;
            chunk
        };
        let (_, calls) = two_frames(
            artifact(vec![chunk(vec![backing(), item(8, FOREGROUND, changed_rect())])]),
            None,
            artifact(vec![chunk(vec![
                backing(),
                invalidated(item(8, FOREGROUND, changed_rect()), Reason::kLayout),
            ])]),
            layer(),
        );
        let mapped_backing = r(8, 18, 34, 44);
        assert_eq!(calls, vec![(mapped_backing, Some((r(10, 20, 30, 40), mapped_backing)))]);
    }
}
