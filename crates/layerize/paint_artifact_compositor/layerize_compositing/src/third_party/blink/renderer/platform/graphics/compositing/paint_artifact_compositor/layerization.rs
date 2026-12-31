//! Blink's ordered paint chunk walk and its pairwise merge policy.
// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:683-978.
use super::super::pending_layer::MergeResult;
use super::*;

/// Each full update receives one artifact and fresh per-walk state. The
/// resident compositor still owns old layer matching and tree publication.
// Kept: blink::PaintArtifactCompositor::Layerizer, paint_artifact_compositor.cc:683-745,966-978.
pub trait ILayerizationEngine {
    fn Layerize(&self, context: LayerizationContext<'_>) -> LayerizationResult;
}

pub struct LayerizationEngine {
    merge: Box<dyn ILayerMergeEngine>,
}

impl Default for LayerizationEngine {
    fn default() -> Self {
        Self::new(Box::new(LayerMergeEngine))
    }
}

impl LayerizationEngine {
    pub fn new(merge: Box<dyn ILayerMergeEngine>) -> Self {
        Self { merge }
    }
}

impl ILayerizationEngine for LayerizationEngine {
    fn Layerize(&self, context: LayerizationContext<'_>) -> LayerizationResult {
        Layerizer::new(context, self.merge.as_ref()).Layerize()
    }
}

pub struct LayerizationResult {
    pub pending_layers: Vec<PendingLayer>,
    pub merged_sticky_transforms: Vec<TransformPaintPropertyNode>,
}

mod layer_merge;
pub use layer_merge::{ILayerMergeEngine, LayerMergeContext, LayerMergeEngine};

pub struct LayerizationContext<'a> {
    pub artifact: &'a Arc<PaintArtifact>,
    pub services: &'a MainPaintServices,
    pub previous_layer_count: usize,
    pub(super) lcd_text_preference_: LcdTextPreference,
    pub(super) device_pixel_ratio_: f32,
    pub(super) needs_update_: &'a UpdateType,
    pub(super) painted_scroll_translations_:
        &'a mut HashMap<TransformPaintPropertyNode, ScrollTranslationInfo>,
    pub(super) range_dependent_scrolls_: &'a mut HashSet<ScrollPaintPropertyNode>,
}

impl LayerizationContext<'_> {
    fn ScrollState(&self) -> CompositingScrollState<'_> {
        CompositingScrollState {
            needs_update: self.needs_update_,
            lcd: &self.lcd_text_preference_,
            painted: self.painted_scroll_translations_,
            services: self.services,
        }
    }

    pub fn MergeContext(&self) -> LayerMergeContext<'_> {
        LayerMergeContext {
            lcd_text_preference: self.lcd_text_preference_,
            device_pixel_ratio: self.device_pixel_ratio_,
            services: self.services,
            scroll: self.ScrollState(),
        }
    }

    /// Visit each chunk once in paint order. Scroll hit tests affect the
    /// compositing decisions of subsequent chunks in this same pass.
    pub fn CreatePendingLayer(&mut self, index: usize, canvas_child_id: DomNodeId) -> PendingLayer {
        self.UpdatePaintedScrollTranslationsBeforeLayerization(index);
        let access = ::paint::artifact::artifact_access();
        let chunk = ArtifactPaintChunk(self.artifact, &access, index).expect("paint chunk");
        let compositing_type = self.ChunkCompositingType(chunk);
        let pending = PendingLayer::new(
            Arc::clone(self.artifact),
            index,
            canvas_child_id,
            compositing_type,
            self.services,
        );
        if {
            static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_DIAG_WILL_CHANGE").is_some())
        } {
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
        pending
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:291-341.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:320-322.
    fn ComputeNeedsCompositedScrolling(&self, cursor: usize) -> bool {
        let artifact = self.artifact;
        let access = ::paint::artifact::artifact_access();
        let chunk =
            ArtifactPaintChunk(artifact, &access, cursor).expect("source current PaintChunk");
        debug_assert!(hit_test_data(chunk).is_some());
        debug_assert!(scroll_translation(hit_test_data(chunk).unwrap()).is_some());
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
                && Some(ChunkUnaliasedClip(next)) == scroll.OverflowClipNode()
                && ChunkUnaliasedEffect(next) == ChunkUnaliasedEffect(chunk)
                && crate::runtime::paint::ChunkOpaqueRect(next).Contains(scroll.ContentsRect());
        }
        true
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:342-414.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:323-325.
    fn UpdatePaintedScrollTranslationsBeforeLayerization(&mut self, cursor: usize) {
        let artifact = self.artifact;
        let services = self.services;
        let access = ::paint::artifact::artifact_access();
        let chunk = ArtifactPaintChunk(artifact, &access, cursor).unwrap();
        let hit = hit_test_data(chunk);
        if let Some(translation) = hit.and_then(scroll_translation) {
            let composited = self.ComputeNeedsCompositedScrolling(cursor);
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
    fn ChunkCompositingType(&self, chunk: &PaintChunk) -> CompositingType {
        let artifact = self.artifact;
        let services = self.services;
        let access = ::paint::artifact::artifact_access();
        let scroll_hit_test_requires_compositing = hit_test_data(chunk)
            .and_then(scroll_translation)
            .map(|translation| self.ScrollState().NeedsCompositedScrolling(&translation))
            .unwrap_or(false);
        if scroll_hit_test_requires_compositing {
            return ChooseChunkCompositingType(ChunkCompositingInput {
                scroll_hit_test_requires_compositing: true,
                ..Default::default()
            });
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
                    input.scrollbar_scroll_requires_compositing =
                        self.ScrollState().NeedsCompositedScrolling(&translation);
                }
            }
        }
        let result = ChooseChunkCompositingType(input);
        if result == CompositingType::kScrollbarLayer {
            assert!(!ChunkPropertiesUnalias(chunk)
                .EffectNode()
                .IsInDrawableCanvasSubtree());
        }
        result
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:442-447.
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:329-330.
    pub fn AddRangeDependentScroll(&mut self, state: &PropertyTreeState) {
        self.range_dependent_scrolls_.insert(
            state
                .TransformNode()
                .NearestScrollTranslationNode()
                .ScrollNode()
                .expect("source scroll node"),
        );
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:683-745.
// One stack frame for the ordered effect walk. Pending layers retain the
// original artifact. The walk cannot detach the root or consume old layers.
struct Layerizer<'a> {
    context: LayerizationContext<'a>,
    merge: &'a dyn ILayerMergeEngine,
    chunk_cursor_: usize,
    pending_layers_: Vec<PendingLayer>,
    merged_sticky_transforms_: Vec<TransformPaintPropertyNode>,
    directly_composited_transforms_: HashSet<TransformPaintPropertyNode>,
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
    fn new(context: LayerizationContext<'a>, merge: &'a dyn ILayerMergeEngine) -> Self {
        Self {
            pending_layers_: Vec::with_capacity(context.previous_layer_count),
            context,
            merge,
            chunk_cursor_: 0,
            merged_sticky_transforms_: Vec::new(),
            directly_composited_transforms_: HashSet::new(),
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
        let scroll = self.context.ScrollState();
        let mut is_composited_scroll =
            |t: &TransformPaintPropertyNode| scroll.NeedsCompositedScrolling(t);
        let Some(mut upcast_result) = group_state.CanUpcastWith(
            &layer.GetPropertyTreeState(),
            self.context.services.features.merge_fixed_layers,
            self.context.services.features.merge_sticky_layers,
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
            self.context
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
            self.merge.CanMergeWithDecompositedBlendMode(
                previous_sibling,
                layer,
                &upcast_result.upcasted_state,
                &self.context.MergeContext(),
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
        self.pending_layers_[layer_index]
            .Upcast(&upcast_result.upcasted_state, self.context.services);
        EffectDecompositionOutcome {
            decomposed: true,
            scroll_range_dependent_upcasts,
            ..Default::default()
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:966-978.
    fn Layerize(mut self) -> LayerizationResult {
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.TraverseEffectGroups",
        );
        let mut stats = LayerizeStats::default();
        let root = RootEffectNode();
        self.LayerizeGroup(&root, InvalidDomNodeId(), false, &mut stats);
        debug_assert_eq!(
            self.chunk_cursor_,
            ArtifactPaintChunkCount(self.context.artifact)
        );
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
        trace.set(
            "max_merge_search_depth",
            stats.max_merge_search_depth as f64,
        );
        drop(trace);
        // Source dependency: third_party/blink/renderer/platform/wtf/vector.h:1678-1684.
        if self.pending_layers_.len() * 2 < self.pending_layers_.capacity() {
            self.pending_layers_
                .shrink_to(self.pending_layers_.len() + self.pending_layers_.len() / 4 + 1);
        }
        LayerizationResult {
            pending_layers: self.pending_layers_,
            merged_sticky_transforms: self.merged_sticky_transforms_,
        }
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
        while self.chunk_cursor_ != ArtifactPaintChunkCount(self.context.artifact) {
            let chunk_index = self.chunk_cursor_;
            let chunk_effect = {
                let access = ::paint::artifact::artifact_access();
                ChunkUnaliasedEffect(
                    ArtifactPaintChunk(self.context.artifact, &access, chunk_index).unwrap(),
                )
            };
            if chunk_effect == *current_group {
                self.pending_layers_.push(
                    self.context
                        .CreatePendingLayer(chunk_index, canvas_child_id),
                );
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
                self.LayerizeGroup(
                    &subgroup,
                    canvas_child_id,
                    subgroup_force_draws_content,
                    stats,
                );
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
                self.pending_layers_
                    .last()
                    .unwrap()
                    .GetPropertyTreeState()
                    .EffectNode()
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
                let participates_in_merge = (self.context.services.features.merge_fixed_layers
                    && transform.RequiresCompositingForFixedPositionOnly())
                    || (self.context.services.features.merge_sticky_layers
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

    // Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.cc:910-955.
    // Searches nearest-first for a merge target. A failed merge that overlaps is
    // a hard barrier: layers behind it cannot be considered without reordering.
    fn SearchMergeCandidate(&mut self, first_layer_in_group: usize) -> MergeSearchStats {
        let new_index = self.pending_layers_.len() - 1;
        let merge_limit =
            usize::try_from(self.context.services.features.layer_merge_distance_limit).unwrap_or(0);
        let composited_transform = self
            .pending_layers_
            .last()
            .unwrap()
            .GetPropertyTreeState()
            .TransformNode()
            .NearestDirectlyCompositedAncestor();
        let mut range_dependent_state = None;
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.SearchMergeCandidate",
        );
        let mut stats = MergeSearchStats::default();
        {
            let context = self.context.MergeContext();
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
                    let merge_result = self.merge.Merge(candidate_layer, &last[0], &context);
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
                    range_dependent_state = range_state;
                    stats.merged = true;
                    break;
                }
                if pending_layers[new_index]
                    .MightOverlap(&pending_layers[candidate_index], self.context.services)
                {
                    pending_layers
                        .last_mut()
                        .unwrap()
                        .SetCompositingTypeToOverlap();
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
        if let Some(state) = range_dependent_state {
            self.context.AddRangeDependentScroll(&state);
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
