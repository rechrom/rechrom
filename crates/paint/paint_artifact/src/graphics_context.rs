#![allow(non_snake_case)]

//! The recording half of the paint context: the PaintController-facing
//! state DrawingRecorder, SubsequenceRecorder, ScopedPaintChunkProperties,
//! DisplayItemCacheSkipper, ScopedEffectivelyInvisible and
//! RecordForeignLayer operate on.
//!
//! Source: platform/graphics/graphics_context.h (GetPaintController) and
//! platform/graphics/paint/paint_controller.h. Blink's painters reach the
//! PaintController through `PaintInfo::context`; in Rechrom the core/paint
//! `PaintContext` (paint_painter_base) owns this GraphicsContext together
//! with its layout-aware painting state and dereferences to it, so painters
//! call the recording methods directly. Nothing here reads a Layout type:
//! the painted object is named only through [`DisplayItemClient`].

use std::sync::Arc;

use paint_input_types::paint_resources::FontFaceCatalog;

use crate::display_item_client::{DisplayItemClient, DisplayItemClientInfo};
use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
use crate::drawing_display_item::{
    CalculateRectKnownToBeOpaqueForRecord, DrawingBackgroundColor, EnclosingRect,
    TightenVisualRect,
};
use crate::paint_property_tree::{PropertyTreeState, TransformPaintPropertyNode};
use crate::recorded_display_item::CaretGeometry;
use crate::{
    DisplayItem, DisplayItemType, PaintController, PaintHitTestData, PaintHitTestOpaqueness,
    PaintRecording, PaintRect, PaintResult, PaintReuseMetrics, PaintSelectionBound,
    PaintTrackedElementSubRect, RasterEffectOutset, RecordedDisplayItem, RecordedDisplayItemKind,
    ScrollbarDisplayItemData, SubsequencesData,
};

/// The open DrawingRecorder / ScrollbarDisplayItem: id, client, chunk
/// properties at begin, visual rect, record begin, kind, scrollbar payload,
/// scroll translation, raster-effect outset, visual-rect accuracy and the
/// cached item it may reuse.
type OpenDrawingRecorder = (
    DisplayItemId,
    DisplayItemClientInfo,
    PropertyTreeState,
    PaintRect,
    usize,
    RecordedDisplayItemKind,
    Option<ScrollbarDisplayItemData>,
    Option<Arc<TransformPaintPropertyNode>>,
    RasterEffectOutset,
    bool,
    Option<usize>,
);

pub struct GraphicsContext<'o> {
    output: &'o mut PaintRecording,
    paint_controller: PaintController,
    drawing_recorder: Option<OpenDrawingRecorder>,
    frame_fonts: Option<FontFaceCatalog>,
    next_property_id: u64,
    paint_under_invalidation_checking: bool,
    skipping_cache_count: usize,
    /// The last client Append() stamped and its occurrence identity. A
    /// node's display items are appended consecutively (save, drawings,
    /// restore), and the resident fragment sidecar it borrows cannot change
    /// during one synchronous recording, so the identity is read once per run
    /// of items instead of once per item.
    last_instance_fragment: usize,
    last_instance_id: u64,
}

/// The owner a recorder scope borrows the GraphicsContext through: the
/// core/paint PaintContext (PaintInfo::context) or a bare GraphicsContext.
/// Recorders hold `&RefCell<C>` exactly as they held the paint context, and
/// reach the recording state only for the duration of one call.
pub trait GraphicsContextOwner {
    fn WithGraphicsContext<R>(&mut self, f: impl FnOnce(&mut GraphicsContext<'_>) -> R) -> R;
    fn ReadGraphicsContext<R>(&self, f: impl FnOnce(&GraphicsContext<'_>) -> R) -> R;
}

impl GraphicsContextOwner for GraphicsContext<'_> {
    #[inline]
    fn WithGraphicsContext<R>(&mut self, f: impl FnOnce(&mut GraphicsContext<'_>) -> R) -> R {
        f(self)
    }
    #[inline]
    fn ReadGraphicsContext<R>(&self, f: impl FnOnce(&GraphicsContext<'_>) -> R) -> R {
        f(self)
    }
}

impl<'o> GraphicsContext<'o> {
    pub fn new(output: &'o mut PaintRecording) -> Self {
        Self {
            output,
            paint_controller: PaintController::default(),
            drawing_recorder: None,
            frame_fonts: None,
            next_property_id: 1,
            paint_under_invalidation_checking:
                foundation::RuntimeEnabledFeatures::PaintUnderInvalidationCheckingEnabled(),
            skipping_cache_count: 0,
            last_instance_fragment: 0,
            last_instance_id: 0,
        }
    }

    /// A PaintController over the previous artifact and its subsequence
    /// markers, with the new artifact prepared (paint_controller.cc:111-124).
    pub fn WithPreviousAndSubsequences(
        output: &'o mut PaintRecording,
        previous: Option<Arc<PaintRecording>>,
        previous_subsequences: SubsequencesData,
    ) -> Self {
        let paint_controller =
            PaintController::WithPreviousAndSubsequences(previous, previous_subsequences);
        paint_controller.PrepareNewArtifact(output);
        Self {
            output,
            paint_controller,
            drawing_recorder: None,
            frame_fonts: None,
            next_property_id: 1,
            paint_under_invalidation_checking:
                foundation::RuntimeEnabledFeatures::PaintUnderInvalidationCheckingEnabled(),
            skipping_cache_count: 0,
            last_instance_fragment: 0,
            last_instance_id: 0,
        }
    }

    /// Local frames share a controller, but their glyph runs use separate
    /// font indices. Save the previous binding for nested frames.
    pub fn ExchangeFrameFonts(&mut self, fonts: Option<FontFaceCatalog>) -> Option<FontFaceCatalog> {
        std::mem::replace(&mut self.frame_fonts, fonts)
    }

    fn FragmentInstanceIdFor<C: DisplayItemClient>(&mut self, client: C) -> u64 {
        let key = client.FragmentInstanceKey();
        if self.last_instance_fragment != key {
            self.last_instance_id = client.FragmentInstanceId();
            self.last_instance_fragment = key;
        }
        self.last_instance_id
    }

    /// Record the LayoutImage paint entry independently from whether its
    /// ImagePainter later emits a DrawImage operation.
    pub fn RecordPaintedLayoutImage(&mut self, image_id: image_resource::ImageId) {
        if image_id != 0 {
            self.output
                .painted_layout_image_resource_ids
                .insert(image_id);
        }
    }

    /// Source: paint_controller.cc:884-887. Paint timing suppression is
    /// thread-local in Blink and in Rechrom's translated scope.
    pub fn SetFirstPainted(&mut self) {
        if crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IgnoreDepth() == 0 {
            self.output.first_painted = true;
        }
    }

    /// Source: html_canvas_painter.cc:48-50. Contentful timing is a document
    /// signal and remains independent from PaintController::SetFirstPainted.
    pub fn SetFirstContentfulPaint(&mut self) {
        if crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IgnoreDepth() == 0 {
            self.output.first_contentful_painted = true;
        }
    }

    /// Source: paint_controller.cc:893-897 and video_painter.cc:58-62.
    pub fn SetImagePainted(&mut self) {
        if crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IgnoreDepth() == 0 {
            self.output.image_painted = true;
        }
    }

    /// Source: paint_controller.cc:889-892 and text_painter.cc:419-422.
    pub fn SetTextPainted(&mut self) {
        if crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IgnoreDepth() == 0 {
            self.output.text_painted = true;
        }
    }

    /// TextPaintTimingDetector::RecordAggregatedText's observation, resolved
    /// by the core/paint aggregation scope.
    pub fn RecordTextPaintObservation(
        &mut self,
        observation: crate::paint_timing::TextPaintObservation,
    ) {
        self.output.text_paint_observations.push(observation);
    }

    /// ImagePaintTimingDetector::RecordImage's observation of one image
    /// paint (PaintTimingDetector::NotifyImagePaint).
    pub fn RecordImagePaintObservation(
        &mut self,
        observation: crate::paint_timing::ImagePaintObservation,
    ) {
        self.output.image_paint_observations.push(observation);
    }

    pub fn Finish(&mut self) -> SubsequencesData {
        self.paint_controller.Finish(self.output)
    }

    /// Source: platform/graphics/paint/paint_controller.cc:154-157.
    /// SVG reference filters need a property-bearing chunk even when their
    /// container contributes no ordinary drawing item.
    pub fn EnsureChunk(&mut self) {
        self.paint_controller.EnsureChunk(self.output);
    }

    pub fn RecordSelectionBounds(
        &mut self,
        start: Option<PaintSelectionBound>,
        end: Option<PaintSelectionBound>,
    ) {
        self.paint_controller
            .RecordSelection(self.output, start, end);
    }

    pub fn RecordAnySelectionWasPainted(&mut self) {
        self.paint_controller
            .RecordAnySelectionWasPainted(self.output);
    }

    pub fn PaintUnderInvalidationCheckingEnabled(&self) -> bool {
        self.paint_under_invalidation_checking
    }

    pub fn SetPaintUnderInvalidationCheckingForTesting(&mut self, enabled: bool) {
        self.paint_under_invalidation_checking = enabled;
    }

    // Source: display_item_cache_skipper.h:18-26 and
    // paint_controller.h:248-261.
    pub fn BeginSkippingCache(&mut self) {
        self.skipping_cache_count += 1;
    }

    pub fn EndSkippingCache(&mut self) {
        assert!(self.skipping_cache_count > 0, "cache skipper is unbalanced");
        self.skipping_cache_count -= 1;
    }

    pub fn IsSkippingCache(&self) -> bool {
        self.skipping_cache_count != 0
    }

    pub fn ApplyCacheSkipping(&self, mut client: DisplayItemClientInfo) -> DisplayItemClientInfo {
        if self.skipping_cache_count != 0 {
            client.is_cacheable = false;
            client.invalidation_reason = Some(foundation::PaintInvalidationReason::kUncacheable);
        }
        client
    }

    pub fn SetCaretGeometry(&mut self, geometry: CaretGeometry) {
        self.output.caret = Some(geometry);
    }

    pub fn CacheMetrics(&self) -> PaintReuseMetrics {
        self.paint_controller.Metrics()
    }

    // paint_controller.cc:UseCachedItemIfPossible. A valid cacheable client
    // moves its old semantic DrawingDisplayItem into the new artifact while
    // the current PrePaint property state is retained by the new PaintChunk.
    pub fn UseCachedDrawingIfPossible<C: DisplayItemClient>(
        &mut self,
        client: C,
        item_type: DisplayItemIdType,
    ) -> bool {
        let id = DisplayItemId {
            client_id: client.ClientId(),
            r#type: item_type,
            fragment: client.DisplayItemFragment(),
        };
        self.UseCachedDrawingWithClient(
            id,
            client.ClientInfo(),
            self.output
                .DebugInfoEnabled()
                .then(|| (client.OwnerNodeId(), client.DebugName())),
        )
    }

    pub fn UseCachedDrawingWithClient(
        &mut self,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        debug: Option<(i32, Arc<str>)>,
    ) -> bool {
        let Some(cached_item) = self.paint_controller.TakeCachedDrawingInto(
            id,
            client,
            self.paint_under_invalidation_checking,
            self.output.items.len(),
        ) else {
            return false;
        };
        let old = &cached_item;
        if let Some((owner, name)) = debug {
            self.output
                .RecordDebugInfo(id.client_id as usize, name, owner);
        }
        self.paint_controller.ProcessNewItem(
            self.output,
            id,
            client,
            old.visual_rect,
            old.draws_content,
            old.raster_effect_outset,
            old.visual_rect_is_accurate,
            old.record_rect_known_to_be_opaque,
            old.record_background,
            old.record_has_text,
        );
        let mut moved = cached_item;
        moved.paint_invalidation_reason = Some(foundation::PaintInvalidationReason::kNone);
        self.output.display_items.make_mut().push(moved);
        true
    }

    /// Source: `paint_controller.cc:337-409` through
    /// `SubsequenceRecorder::UseCachedSubsequenceIfPossible`.
    pub fn UseCachedSubsequenceIfPossible(
        &mut self,
        client_id: u64,
        client: DisplayItemClientInfo,
        debug: Option<(i32, Arc<str>)>,
    ) -> Option<PaintResult> {
        if let Some((owner, name)) = debug {
            self.output.RecordDebugInfo(client_id as usize, name, owner);
        }
        self.paint_controller.UseCachedSubsequenceIfPossible(
            self.output,
            client_id,
            client,
            self.paint_under_invalidation_checking,
        )
    }

    /// Source: `paint_controller.cc:411-418`.
    pub fn BeginSubsequence(&mut self, client_id: u64, debug: Option<(i32, Arc<str>)>) -> usize {
        if let Some((owner, name)) = debug {
            self.output.RecordDebugInfo(client_id as usize, name, owner);
        }
        self.paint_controller
            .BeginSubsequence(client_id, self.output)
    }

    /// Source: `paint_controller.cc:420-460`.
    pub fn EndSubsequence(&mut self, subsequence_index: usize) {
        self.paint_controller
            .EndSubsequence(subsequence_index, self.output);
    }

    pub fn SetSubsequencePaintResult(&mut self, subsequence_index: usize, result: PaintResult) {
        self.paint_controller
            .SetSubsequencePaintResult(subsequence_index, result);
    }

    // `track_caller`: the S7.0 evidence counter names the appending call
    // site (S7 design section 4, S7.0 counter 2).
    #[track_caller]
    pub fn Append<C: DisplayItemClient>(&mut self, mut item: DisplayItem, node: C) {
        item.fragment_instance_id = self.FragmentInstanceIdFor(node);
        // ShapeResultBloberizer builds each run from its own SkFont
        // (shape_result_bloberizer.cc:170-185). Retain the index owner
        // with the recorded op, including cached drawings and skip-ink.
        if self.frame_fonts.is_some()
            && ((item.r#type == DisplayItemType::kDrawGlyphRun && item.typeface.is_none())
                || !item.decoration_ink_runs.is_empty())
        {
            item.frame_fonts = self.frame_fonts.clone();
        }
        // Blink records save/restore/clip inside PaintRecords, not as drawing
        // DisplayItems. They must neither consume a pending scope ID nor create
        // a fallback identity. The existing flat replay ABI retains the ops.
        if self.drawing_recorder.is_some()
            || (item.r#type as u8) < (DisplayItemType::kDrawRect as u8)
        {
            // S7.0 evidence (S7 design F1/F5, section 4): a non-drawing op
            // outside any DrawingRecorder lies between item ranges and only
            // the whole-recording flat replay reads it.
            if self.drawing_recorder.is_none() && crate::s7_evidence::Enabled() {
                crate::s7_evidence::NoteNonDrawingAppend(std::panic::Location::caller());
            }
            std::sync::Arc::make_mut(&mut self.output.items).push(item);
            return;
        }
        // Blink's fallback ID is a semantic DisplayItem ID, not a Skia opcode.
        // The standalone stream remains flat; scopes supply the outer ID.
        let id = DisplayItemId {
            client_id: node.ClientId(),
            r#type: DisplayItemIdType::PaintPhaseToDrawingType(item.phase),
            fragment: node.DisplayItemFragment(),
        };
        let client = self.ApplyCacheSkipping(node.ClientInfo());
        self.output.RecordDebugInfoWith(
            id.client_id as usize,
            || node.DebugName(),
            node.OwnerNodeId(),
        );
        let (visual_rect, visual_rect_is_accurate) = TightenVisualRect(
            item.rect,
            std::slice::from_ref(&item),
        );
        let raster_effect_outset = node.VisualRectOutsetForRasterEffects();
        let rect_known_to_be_opaque =
            CalculateRectKnownToBeOpaqueForRecord(visual_rect, std::slice::from_ref(&item));
        let record_background =
            DrawingBackgroundColor(id, visual_rect, std::slice::from_ref(&item));
        let record_has_text = item.r#type == DisplayItemType::kDrawGlyphRun;
        self.paint_controller
            .CountRecordedItem(RecordedDisplayItemKind::Drawing);
        self.paint_controller.ProcessNewItem(
            self.output,
            id,
            client,
            visual_rect,
            true,
            raster_effect_outset,
            visual_rect_is_accurate,
            rect_known_to_be_opaque,
            record_background,
            record_has_text,
        );
        self.output.display_items.make_mut().push(RecordedDisplayItem {
            is_cacheable: client.is_cacheable,
            is_tombstone: false,
            paint_invalidation_reason: client.invalidation_reason,
            scrollbar: None,
            foreign_layer: None,
            kind: RecordedDisplayItemKind::Drawing,
            scroll_translation: None,
            id,
            visual_rect,
            visual_rect_is_accurate,
            draws_content: true,
            raster_effect_outset,
            record_rect_known_to_be_opaque: rect_known_to_be_opaque,
            record_background,
            record_has_text,
            record_begin: self.output.items.len(),
            record_end: self.output.items.len() + 1,
            record_source: None,
        });
        std::sync::Arc::make_mut(&mut self.output.items).push(item);
        self.paint_controller
            .CheckNewItem(self.output, self.skipping_cache_count != 0);
    }

    pub fn InDrawingRecorder(&self) -> bool {
        self.drawing_recorder.is_some()
    }

    /// Source: graphics_context.cc DrawRecord (canvas->drawPicture). Draws a
    /// nested record (PaintRecordBuilder::EndRecording) into the open
    /// DrawingRecorder: its ops become part of that drawing's own op range.
    pub fn DrawRecord(&mut self, ops: Vec<DisplayItem>) {
        assert!(
            self.drawing_recorder.is_some(),
            "a nested record is drawn inside a DrawingRecorder"
        );
        std::sync::Arc::make_mut(&mut self.output.items).extend(ops);
    }

    pub fn BeginDrawingRecorder<C: DisplayItemClient>(
        &mut self,
        node: C,
        item_type: DisplayItemIdType,
        visual_rect: PaintRect,
    ) {
        let client_id = node.ClientId();
        self.output.RecordDebugInfoWith(
            client_id as usize,
            || node.DebugName(),
            node.OwnerNodeId(),
        );
        self.BeginDrawingRecorderWithClient(
            DisplayItemId {
                client_id,
                r#type: item_type,
                fragment: node.DisplayItemFragment(),
            },
            node.ClientInfo(),
            visual_rect,
        );
        if let Some(recorder) = &mut self.drawing_recorder {
            recorder.8 = node.VisualRectOutsetForRasterEffects();
            recorder.9 = node.HasSelfVisualOverflow();
        }
    }

    /// Whether client debug names are recorded (PaintDebugInfoEnabled); a
    /// caller builds a DebugName only when this holds.
    pub fn DebugInfoEnabled(&self) -> bool {
        self.output.DebugInfoEnabled()
    }

    pub fn RegisterAuxiliaryClient(
        &mut self,
        id: u64,
        owner_node_id: i32,
        debug_name: impl FnOnce() -> std::sync::Arc<str>,
    ) {
        self.output
            .RecordDebugInfoWith(id as usize, debug_name, owner_node_id);
    }

    pub fn BeginDrawingRecorderWithClient(
        &mut self,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        visual_rect: PaintRect,
    ) {
        assert!(!self.InDrawingRecorder(), "DrawingRecorders cannot nest");
        self.drawing_recorder = Some((
            id,
            client,
            self.chunk_properties(),
            visual_rect,
            self.output.items.len(),
            RecordedDisplayItemKind::Drawing,
            None,
            None,
            RasterEffectOutset::kNone,
            true,
            None,
        ));
    }

    pub fn BeginScrollbarDisplayItem(
        &mut self,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        visual_rect: PaintRect,
        scroll_translation: Option<std::sync::Arc<TransformPaintPropertyNode>>,
        scrollbar: ScrollbarDisplayItemData,
        raster_effect_outset: RasterEffectOutset,
    ) {
        assert!(
            !self.InDrawingRecorder(),
            "ScrollbarDisplayItem is an outer item"
        );
        assert!(
            id.r#type == DisplayItemIdType::kScrollbarHorizontal
                || id.r#type == DisplayItemIdType::kScrollbarVertical
        );
        assert!(RecordedDisplayItem::IsScrollbarElementId(
            scrollbar.element_id
        ));
        debug_assert!(
            scroll_translation
                .as_ref()
                .is_none_or(|translation| {
                    crate::property_cell::with_access(|access| translation.ScrollNode(access).is_some())
                }),
            "ScrollbarDisplayItem scroll translation must own a ScrollNode"
        );
        self.drawing_recorder = Some((
            id,
            client,
            self.chunk_properties(),
            visual_rect,
            self.output.items.len(),
            RecordedDisplayItemKind::Scrollbar,
            Some(scrollbar),
            scroll_translation,
            raster_effect_outset,
            true,
            None,
        ));
    }

    /// Source: `drawing_recorder.h:76-79`.
    pub fn UniteDrawingRecorderVisualRect(&mut self, rect: PaintRect) {
        let recorder = self
            .drawing_recorder
            .as_mut()
            .expect("DrawingRecorder must be active");
        recorder.3.union(rect);
    }

    pub fn EndDrawingRecorder(&mut self) {
        let (
            id,
            client,
            properties,
            visual_rect,
            record_begin,
            kind,
            scrollbar,
            scroll_translation,
            raster_effect_outset,
            visual_rect_is_accurate,
            _cached_item,
        ) = self
            .drawing_recorder
            .take()
            .expect("DrawingRecorder must be active");
        let client = self.ApplyCacheSkipping(client);
        let record_end = self.output.items.len();
        let (mut visual_rect, tightened) = if kind == RecordedDisplayItemKind::Drawing {
            TightenVisualRect(
                visual_rect,
                &self.output.items[record_begin..record_end],
            )
        } else {
            (EnclosingRect(visual_rect), false)
        };
        // Source: paint_chunks_to_cc_layer.cc:806-814. A reference filter can
        // produce pixels outside every source DrawingDisplayItem (or with no
        // source pixels at all). PendingLayer is sized from PaintChunk bounds
        // before PaintChunksToCcLayer records its synthetic empty visual op, so
        // retain that same producer-owned output bound on the resident chunk.
        // This prevents cc from allocating only the unfiltered source extent.
        if kind == RecordedDisplayItemKind::Drawing {
            if let Some(filtered) = crate::property_cell::with_access(|access| {
                properties.effect.state(access).compositor.filter_output_bounds
            }) {
                visual_rect.union(filtered);
            }
        }
        let visual_rect_is_accurate = visual_rect_is_accurate || tightened;
        // DrawingDisplayItem uses !record.empty(), including state ops.
        // ScrollbarDisplayItem is independently drawable, without a PaintRecord.
        let draws_content =
            kind == RecordedDisplayItemKind::Scrollbar || record_begin != record_end;
        self.paint_controller
            .UpdateCurrentPaintChunkProperties(properties);
        let rect_known_to_be_opaque = if kind == RecordedDisplayItemKind::Drawing {
            CalculateRectKnownToBeOpaqueForRecord(
                visual_rect,
                &self.output.items[record_begin..record_end],
            )
        } else {
            PaintRect::default()
        };
        let mut record_background = Default::default();
        let mut record_has_text = false;
        if kind == RecordedDisplayItemKind::Drawing {
            let record = &self.output.items[record_begin..record_end];
            if draws_content {
                record_background = DrawingBackgroundColor(id, visual_rect, record);
                record_has_text = record
                    .iter()
                    .any(|op| op.r#type == DisplayItemType::kDrawGlyphRun);
            }
        }
        self.paint_controller.CountRecordedItem(kind);
        self.paint_controller.ProcessNewItem(
            self.output,
            id,
            client,
            visual_rect,
            draws_content,
            raster_effect_outset,
            visual_rect_is_accurate,
            rect_known_to_be_opaque,
            record_background,
            record_has_text,
        );
        self.output.display_items.make_mut().push(RecordedDisplayItem {
            is_cacheable: client.is_cacheable,
            is_tombstone: false,
            paint_invalidation_reason: client.invalidation_reason,
            scrollbar,
            foreign_layer: None,
            kind,
            scroll_translation,
            id,
            visual_rect,
            visual_rect_is_accurate,
            draws_content,
            raster_effect_outset,
            record_rect_known_to_be_opaque: rect_known_to_be_opaque,
            record_background,
            record_has_text,
            record_begin,
            record_end,
            record_source: None,
        });
        self.paint_controller
            .CheckNewItem(self.output, self.skipping_cache_count != 0);
    }

    /// Package-boundary half of `PaintController::CreateAndAppend` used by
    /// `RecordForeignLayer`; the source-shaped orchestration remains in
    /// `foreign_layer_display_item.rs`.
    pub fn AppendForeignLayerDisplayItem(
        &mut self,
        mut item: RecordedDisplayItem,
        client: DisplayItemClientInfo,
    ) {
        assert!(!self.InDrawingRecorder());
        assert_eq!(item.kind, RecordedDisplayItemKind::ForeignLayer);
        assert!(item.id.r#type.IsForeignLayerType());
        let client = self.ApplyCacheSkipping(client);
        item.is_cacheable = client.is_cacheable;
        item.paint_invalidation_reason = client.invalidation_reason;
        item.record_begin = self.output.items.len();
        item.record_end = item.record_begin;
        self.paint_controller.ProcessNewItem(
            self.output,
            item.id,
            client,
            item.visual_rect,
            true,
            item.raster_effect_outset,
            item.visual_rect_is_accurate,
            PaintRect::default(),
            Default::default(),
            false,
        );
        self.output.display_items.make_mut().push(item);
        self.paint_controller
            .CheckNewItem(self.output, self.skipping_cache_count != 0);
    }

    // Source: paint_controller.cc:204-218 and paint_chunker.cc:300-339. The
    // caller supplies the actual
    // border-box state and ScrollTranslation node from PrePaint.
    pub fn RecordScrollHitTestData<C: DisplayItemClient>(
        &mut self,
        node: C,
        rect: PaintRect,
        opaqueness: PaintHitTestOpaqueness,
        scroll_translation: std::sync::Arc<TransformPaintPropertyNode>,
        scrolling_contents_cull_rect: PaintRect,
    ) {
        let id = DisplayItemId {
            client_id: node.ClientId(),
            r#type: DisplayItemIdType::kScrollHitTest,
            fragment: node.DisplayItemFragment(),
        };
        let client = node.ClientInfo();
        self.output.RecordDebugInfoWith(
            id.client_id as usize,
            || node.DebugName(),
            node.OwnerNodeId(),
        );
        self.paint_controller.RecordScrollHitTestData(
            self.output,
            id,
            client,
            rect,
            opaqueness,
            PaintHitTestData {
                touch_action_rects: Vec::new(),
                wheel_event_rects: Vec::new(),
                xr_regions: Vec::new(),
                scroll_hit_test_rect: rect,
                scroll_translation: Some(scroll_translation),
                scrolling_contents_cull_rect,
            },
        );
    }

    /// Source: object_painter.cc:142-158 and paint_controller.cc:159-174.
    /// The core/paint caller supplies the client's event-handler facts
    /// (effective allowed touch action, blocking wheel handler).
    pub fn RecordHitTestDataForClient<C: DisplayItemClient>(
        &mut self,
        node: C,
        client_id: u64,
        client: DisplayItemClientInfo,
        rect: PaintRect,
        touch_action: foundation::TouchAction,
        blocking_wheel: bool,
        opaqueness: PaintHitTestOpaqueness,
    ) {
        let id = DisplayItemId {
            client_id,
            r#type: DisplayItemIdType::kHitTest,
            fragment: node.DisplayItemFragment(),
        };
        if client_id == node.ClientId() {
            self.output.RecordDebugInfoWith(
                id.client_id as usize,
                || node.DebugName(),
                node.OwnerNodeId(),
            );
        }
        self.paint_controller.RecordHitTestData(
            self.output,
            id,
            client,
            rect,
            touch_action,
            blocking_wheel,
            opaqueness,
        );
    }

    /// Source: svg_model_object_painter.cc:40-53 and
    /// paint_controller.cc:176-188.
    pub fn RecordRegionCaptureData<C: DisplayItemClient>(
        &mut self,
        node: C,
        crop_id: [u64; 2],
        rect: PaintRect,
    ) {
        self.RecordRegionCaptureDataWithClient(
            node,
            node.ClientId(),
            node.ClientInfo(),
            crop_id,
            rect,
        );
    }

    pub fn RecordRegionCaptureDataWithClient<C: DisplayItemClient>(
        &mut self,
        node: C,
        client_id: u64,
        client: DisplayItemClientInfo,
        crop_id: [u64; 2],
        rect: PaintRect,
    ) {
        debug_assert_ne!(crop_id, [0; 2]);
        let id = DisplayItemId {
            client_id,
            r#type: DisplayItemIdType::kRegionCapture,
            fragment: node.DisplayItemFragment(),
        };
        if client_id == node.ClientId() {
            self.output.RecordDebugInfoWith(
                id.client_id as usize,
                || node.DebugName(),
                node.OwnerNodeId(),
            );
        }
        self.paint_controller
            .RecordRegionCaptureData(self.output, id, client, crop_id, rect);
    }

    /// Source: box_painter.cc:30-33 and paint_controller.cc:190-202. The
    /// core/paint caller converts the element's tracked sub-rects.
    pub fn RecordTrackedElementDataForClient<C: DisplayItemClient>(
        &mut self,
        node: C,
        client_id: u64,
        client: DisplayItemClientInfo,
        element_paint_rect: PaintRect,
        sub_rects: &[PaintTrackedElementSubRect],
    ) {
        let id = DisplayItemId {
            client_id,
            r#type: DisplayItemIdType::kTrackedElement,
            fragment: node.DisplayItemFragment(),
        };
        if client_id == node.ClientId() {
            self.output.RecordDebugInfoWith(
                id.client_id as usize,
                || node.DebugName(),
                node.OwnerNodeId(),
            );
        }
        self.paint_controller.RecordTrackedElementData(
            self.output,
            id,
            client,
            element_paint_rect,
            sub_rects,
        );
    }

    // Source: scrollable_area_painter.cc:97-114 and
    // paint_controller.cc:204-218. A resizer uses the scroll-corner client,
    // its own display-item type, and deliberately has no scroll translation:
    // the metadata exists only to force touch resizing onto the main thread.
    pub fn RecordResizerScrollHitTestData<C: DisplayItemClient>(
        &mut self,
        node: C,
        client_id: u64,
        client: DisplayItemClientInfo,
        rect: PaintRect,
    ) {
        let id = DisplayItemId {
            client_id,
            r#type: DisplayItemIdType::kResizerScrollHitTest,
            fragment: node.DisplayItemFragment(),
        };
        let mut data = PaintHitTestData::default();
        data.scroll_hit_test_rect = rect;
        self.paint_controller.RecordScrollHitTestData(
            self.output,
            id,
            client,
            rect,
            PaintHitTestOpaqueness::Mixed,
            data,
        );
    }

    pub fn SetNextPropertyId(&mut self, next: u64) {
        self.next_property_id = next;
    }

    pub fn AllocatePropertyId(&mut self) -> u64 {
        let id = self.next_property_id;
        self.next_property_id += 1;
        id
    }

    pub fn chunk_properties(&self) -> PropertyTreeState {
        self.paint_controller.CurrentPaintChunkProperties().clone()
    }

    /// The current chunk state, borrowed (no node references taken).
    pub fn CurrentPaintChunkProperties(&self) -> &PropertyTreeState {
        self.paint_controller.CurrentPaintChunkProperties()
    }

    pub fn update_chunk_properties(&mut self, properties: PropertyTreeState) {
        self.paint_controller
            .UpdateCurrentPaintChunkProperties(properties);
    }

    /// ScopedPaintChunkProperties entry: set `properties` and move the
    /// replaced state out for the scope's restore.
    pub fn replace_chunk_properties(&mut self, properties: PropertyTreeState) -> PropertyTreeState {
        self.paint_controller
            .ReplaceCurrentPaintChunkProperties(properties)
    }

    pub fn replace_chunk_id_and_properties_raw(
        &mut self,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        properties: PropertyTreeState,
    ) -> PropertyTreeState {
        self.paint_controller
            .ReplaceCurrentPaintChunkIdAndProperties(id, client, properties)
    }

    /// ScopedPaintChunkProperties exit (scoped_paint_chunk_properties.h:
    /// 68-75).
    pub fn restore_chunk_properties(&mut self, previous: PropertyTreeState) {
        self.paint_controller
            .RestoreCurrentPaintChunkProperties(previous);
    }

    /// update_chunk_properties for a borrowed state; the live nodes are
    /// referenced only when the current chunk state changes.
    pub fn update_chunk_properties_ref(&mut self, properties: &PropertyTreeState) {
        self.paint_controller
            .UpdateCurrentPaintChunkPropertiesRef(properties);
    }

    pub fn SetCurrentEffectivelyInvisible(&mut self, invisible: bool) {
        self.paint_controller
            .SetCurrentEffectivelyInvisible(invisible);
    }

    pub fn CurrentEffectivelyInvisible(&self) -> bool {
        self.paint_controller.CurrentEffectivelyInvisible()
    }

    pub fn NumNewChunks(&self) -> usize {
        self.paint_controller.NumNewChunks(self.output)
    }

    pub fn LastChunkProperties(&self) -> Option<PropertyTreeState> {
        self.paint_controller
            .LastChunk(&crate::artifact_access::artifact_access(), self.output)
            .map(|chunk| chunk.properties.clone())
    }

    /// `LastChunkProperties() == properties` (paint_layer_painter.cc:241-248)
    /// without cloning the last chunk's property-node references. True when
    /// there is no chunk, matching the caller's `NumNewChunks() > 0` guard.
    pub fn LastChunkPropertiesSameNodes(&self, properties: &PropertyTreeState) -> bool {
        self.paint_controller
            .LastChunk(&crate::artifact_access::artifact_access(), self.output)
            .is_none_or(|chunk| chunk.properties.same_nodes(properties))
    }

    pub fn LastChunkBounds(&self) -> Option<PaintRect> {
        self.paint_controller
            .LastChunk(&crate::artifact_access::artifact_access(), self.output)
            .map(|chunk| chunk.bounds)
    }

    pub fn CurrentChunkIsNonEmptyAndTransparentToHitTest(&self) -> bool {
        self.paint_controller
            .CurrentChunkIsNonEmptyAndTransparentToHitTest(self.output)
    }

    /// UpdateCurrentPaintChunkProperties with a new chunk id, for a borrowed
    /// state (the live nodes are referenced only when the state changes).
    pub fn update_chunk_id_and_properties_ref_raw(
        &mut self,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        properties: &PropertyTreeState,
    ) {
        self.paint_controller
            .UpdateCurrentPaintChunkIdAndPropertiesRef(id, client, properties);
    }

    pub fn update_chunk_id_and_properties_raw(
        &mut self,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        properties: PropertyTreeState,
    ) {
        self.paint_controller
            .UpdateCurrentPaintChunkIdAndProperties(id, client, properties);
    }
}
