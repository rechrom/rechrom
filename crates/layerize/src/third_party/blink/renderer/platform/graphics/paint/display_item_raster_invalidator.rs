// Copyright 2015 The Chromium Authors. BSD-style license in LICENSE.
// Source: third_party/blink/renderer/platform/graphics/paint/display_item_raster_invalidator.{h,cc}.
use super::raster_invalidator::{ClientIsOldOrNew, DisplayItemClientId, RasterInvalidatorSink};
use crate::{
    adapter::geometry::{Rect, RectF, ToEnclosingRect},
    commit::skia_region::SkRegion,
    runtime::paint::{CpuGeometryMapper, DisplayItem, RecordedDisplayItemKind},
    third_party::blink::renderer::platform::graphics::compositing::chunk_to_layer_mapper::ChunkToLayerMapper,
};
use foundation::{IsFullPaintInvalidationReason, PaintInvalidationReason as Reason};
use std::collections::HashMap;

// The DisplayItem accessors of display_item.h:215-262, as layer-space
// integer rects.
fn enclosing(r: paint_artifact::PaintRect) -> Rect {
    ToEnclosingRect(RectF::new(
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
/// ScrollbarDisplayItem::NeedsUpdateDisplay (scrollbar_display_item.cc),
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
    mapper_: &'a ChunkToLayerMapper<'a, CpuGeometryMapper<SkRegion>>,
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
        mapper: &'a ChunkToLayerMapper<'a, CpuGeometryMapper<SkRegion>>,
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
                    let visual_area = i64::from(visual_rect.width) * i64::from(visual_rect.height);
                    let selected_area = i64::from(image_decoration_rect.width)
                        * i64::from(image_decoration_rect.height);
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
                    rounded_clip_context.Inset(-1, -1, -1, -1);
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
        if !IsFullPaintInvalidationReason(reason) && (old.x != new.x || old.y != new.y) {
            reason = Reason::kLayout;
        }
        if IsFullPaintInvalidationReason(reason) {
            self.GenerateFullRasterInvalidation(id, old, new, reason);
            return;
        }
        debug_assert_eq!((old.x, old.y), (new.x, new.y));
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
        debug_assert_eq!((old.x, old.y), (new.x, new.y));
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
    let delta = new.width - old.width;
    if delta > 0 {
        return Rect::new(location.x + old.width, location.y, delta, new.height);
    }
    if delta < 0 {
        return Rect::new(location.x + new.width, location.y, -delta, old.height);
    }
    Rect::default()
}
fn ComputeBottomDelta(location: Rect, old: Rect, new: Rect) -> Rect {
    let delta = new.height - old.height;
    if delta > 0 {
        return Rect::new(location.x, location.y + old.height, new.width, delta);
    }
    if delta < 0 {
        return Rect::new(location.x, location.y + new.height, old.width, -delta);
    }
    Rect::default()
}
