// Translation status: complete
// Copyright 2021 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:1-31.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:32-38.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:104-109.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:143-145.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:286-293.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:1-42.
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:930-931.
// Rust modules replace include guards, includes, exports and namespaces.

use crate::cc::layers::layer::{LayerContext, MainLayerHostId};
use super::paint_artifact_compositor::{
    ClipPaintPropertyNode, DisplayItem, DomNodeId, EffectPaintPropertyNode, GeometryMapperContext,
    InvalidDomNodeId, LayerSelection, MainPaintServices, PaintArtifact, PaintChunk,
    PaintChunkSubset, PaintPropertyChange, PropertyTreeState, TransformPaintPropertyNode,
};
use crate::{
    commit::{geometry::{Rect, RectF, Size, SizeF, ToEnclosingRect, Vector2dF}, property_types::BlendMode},
    cc::{
        input::hit_test_opaqueness::{
            HitTestOpaqueness, HitTestOpaquenessToString, UnionHitTestOpaqueness,
        },
        layers::layer::{Layer, LayerRef},
    },
    runtime::paint::{
        ArtifactClientDebugName, ArtifactClientOwnerNodeId, ArtifactPaintChunk,
        ArtifactDisplayItemType, DisplayItemGetType,
        ArtifactPaintChunkCount, ChunkBackgroundColor, ChunkBounds, ChunkClientId,
        ChunkFirstDisplayItem, ChunkFirstDisplayItemIsForeignLayerVideo, ChunkHasHitTestData,
        ChunkHasText, ChunkHitTestOpaqueness, ChunkNonCompositedScrollTranslation,
        ChunkPropertiesUnalias, ChunkRectKnownToBeOpaque, ChunkTextKnownToBeOnOpaqueBackground,
        CreateOrReuseScrollbarLayer, DisplayItemForeignLayer, DisplayItemIsScrollbar,
        ForeignLayerVisualRect, ForeignVideoPresentationStyle, PendingUpcastResult,
    },
    third_party::blink::renderer::platform::graphics::paint::{
        float_clip_rect::FloatClipRect, geometry_mapper::GeometryMapper,
        geometry_mapper_clip_cache::OverlayScrollbarClipBehavior,
    },
};
use compositor_values::color4f::Color4f;
use ::paint::artifact::ArtifactAccess;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    sync::Arc,
};

const K_NOT_FOUND: usize = usize::MAX;

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:48-55.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompositingType {
    kScrollHitTestLayer,
    kForeignLayer,
    kScrollbarLayer,
    kOverlap,
    #[default]
    kOther,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:101-113.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MergeResult {
    pub merged: bool,
    pub scroll_range_dependent: bool,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/paint_artifact_compositor.h:33-42
// (LCDTextPreference).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LcdTextPreference {
    kStronglyPreferred,
    kWeaklyPreferred,
    kIgnored,
}

/// GeometryMapper::LocalToAncestorVisualRect's mapped rect and tightness.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PendingMappedVisualRect {
    pub rect: RectF,
    pub is_tight: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingLayerJson {
    pub debug_name: String,
    pub bounds: RectF,
    pub rect_known_to_be_opaque: RectF,
    pub text_known_to_be_on_opaque_background: bool,
    pub property_tree_state: String,
    pub offset_of_decomposited_transforms: Vector2dF,
    pub paint_chunks: String,
    pub draws_content: bool,
    pub is_solid_color: bool,
    pub hit_test_opaqueness: String,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:147-159.
pub const fn RequiresOwnLayer(compositing_type: CompositingType) -> bool {
    !matches!(
        compositing_type,
        CompositingType::kOverlap | CompositingType::kOther
    )
}

// Source: ui/gfx/color_utils.cc:577-614 (GetResultingPaintColor). Native
// SkColor channels are quantized before blending and ClampRound'ed afterwards.
pub fn GetResultingPaintColor(f: Color4f, b: Color4f) -> Color4f {
    let q = |v: f32| (v * 255.).round().clamp(0., 255.);
    let (fa, ba) = (q(f.alpha), q(b.alpha));
    let alpha = fa / 255.;
    let f = [q(f.red), q(f.green), q(f.blue), 255.];
    let b = [q(b.red), q(b.green), q(b.blue), ba];
    let value = if alpha == 0. {
        b
    } else if alpha == 1. {
        f
    } else {
        let n = 255. * alpha + ba * (1. - alpha);
        if n == 0. {
            [0.; 4]
        } else {
            let fw = 255. * alpha / n;
            let bw = ba * (1. - alpha) / n;
            [
                (f[0] * fw + b[0] * bw).round(),
                (f[1] * fw + b[1] * bw).round(),
                (f[2] * fw + b[2] * bw).round(),
                n.round(),
            ]
        }
    };
    Color4f {
        red: value[0] / 255.,
        green: value[1] / 255.,
        blue: value[2] / 255.,
        alpha: value[3] / 255.,
    }
}

// The GeometryMapper and gfx operations PendingLayer's merge reads
// (pending_layer.cc:204-522), over Paint's GeometryMapper context.
fn VisibilityLimit(services: &MainPaintServices, state: &PropertyTreeState) -> Option<RectF> {
    GeometryMapper::<GeometryMapperContext>::VisibilityLimit(services.GeometryMapper(), state)
}
fn MightOverlapForCompositing(
    services: &MainPaintServices,
    a: RectF,
    sa: &PropertyTreeState,
    b: RectF,
    sb: &PropertyTreeState,
) -> bool {
    GeometryMapper::<GeometryMapperContext>::MightOverlapForCompositing(
        services.GeometryMapper(),
        &a,
        sa,
        &b,
        sb,
    )
}
fn MapLocalToAncestorVisualRect(
    services: &MainPaintServices,
    s: &PropertyTreeState,
    d: &PropertyTreeState,
    r: RectF,
) -> PendingMappedVisualRect {
    let mut value = FloatClipRect::FromRect(r);
    GeometryMapper::<GeometryMapperContext>::LocalToAncestorVisualRect(
        services.GeometryMapper(),
        s,
        d,
        &mut value,
        OverlayScrollbarClipBehavior::kIgnoreOverlayScrollbarSize,
        Default::default(),
    );
    PendingMappedVisualRect {
        rect: *value.Rect(),
        is_tight: value.IsTight(),
    }
}
// Source: ui/gfx/geometry/rect_f.cc:338-370. Preserve float area/tie order.
fn MaximumCoveredRect(a: RectF, b: RectF) -> RectF {
    let mut max = a;
    let area = |r: RectF| r.width() * r.height();
    let mut ma = area(a);
    if area(b) > ma {
        max = b;
        ma = area(b);
    }
    let x = a.x().max(b.x());
    let y = a.y().max(b.y());
    let r = a.right().min(b.right());
    let bot = a.bottom().min(b.bottom());
    let intersection = if x <= r && y <= bot {
        RectF::FromXYWH(x, y, r - x, bot - y)
    } else {
        RectF::default()
    };
    if intersection.width() != 0. || intersection.height() != 0. {
        let vy = a.y().min(b.y());
        let vertical = RectF::FromXYWH(
            intersection.x(),
            vy,
            intersection.width(),
            a.bottom().max(b.bottom()) - vy,
        );
        if area(vertical) > ma {
            max = vertical;
            ma = area(vertical);
        }
        let hx = a.x().min(b.x());
        let horizontal = RectF::FromXYWH(
            hx,
            intersection.y(),
            a.right().max(b.right()) - hx,
            intersection.height(),
        );
        if area(horizontal) > ma {
            max = horizontal;
        }
    }
    max
}
fn UnionRects(mut a: RectF, b: RectF) -> RectF {
    a.Union(b);
    a
}
// Source: ui/gfx/geometry/rect_conversions.cc:113-120.
fn ToRoundedRect(r: RectF) -> Rect {
    Rect::FromBounds(
        r.x().round() as i32,
        r.y().round() as i32,
        r.right().round() as i32,
        r.bottom().round() as i32,
    )
}

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:250-284.
// PaintChunkSubset retains the exact Arc<PaintArtifact> and chunk indices.
// Property-tree members are Paint-owned handles. LayerRef is the canonical
// cc::Layer strong owner. No field is a Page/tree/artifact snapshot.
pub struct PendingLayer {
    chunks_: PaintChunkSubset,
    property_tree_state_: PropertyTreeState,
    non_composited_scroll_translations_: Vec<TransformPaintPropertyNode>,
    bounds_: RectF,
    rect_known_to_be_opaque_: RectF,
    solid_color_chunk_index_: usize,
    opaque_solid_color_layers_only: bool,
    offset_of_decomposited_transforms_: Vector2dF,
    cc_layer_: Option<LayerRef>,
    content_layer_client_: Option<super::content_layer_client_impl::ContentLayerClientRef>,
    change_of_decomposited_transforms_: PaintPropertyChange,
    compositing_type_: CompositingType,
    hit_test_opaqueness_: HitTestOpaqueness,
    merged_across_compositing_boundary_count_: i32,
    canvas_child_id_: DomNodeId,
    has_text_: bool,
    draws_content_: bool,
    text_known_to_be_on_opaque_background_: bool,
    has_decomposited_blend_mode_: bool,
}
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:45;
// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:81-86.
// Rust's resident field ownership traces and retains these exact owners through
// the type graph, replacing Oilpan's explicit Visitor calls.

impl PendingLayer {
    pub fn GetCanvasChildPaintRecordReadLease(
        &self,
        c: &LayerContext<'_>,
    ) -> Option<super::content_layer_client_impl::CanvasChildPaintRecordReadLease> {
        self.content_layer_client_
            .as_ref()?
            .GetCanvasChildPaintRecordReadLease(c)
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:40-43;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:44-79.
    pub fn new(
        artifact: Arc<PaintArtifact>,
        first_chunk_index: usize,
        canvas_child_id: DomNodeId,
        compositing_type: CompositingType,
        services: &MainPaintServices,
    ) -> Self {
        let access = ::paint::artifact::artifact_access();
        let first_chunk = ArtifactPaintChunk(&artifact, &access, first_chunk_index)
            .expect("source first PaintChunk belongs to PaintArtifact");
        debug_assert!(!RequiresOwnLayer(compositing_type) || (first_chunk.size() as usize) <= 1);
        let property_tree_state = ChunkPropertiesUnalias(first_chunk);
        let mut bounds = ChunkBounds(first_chunk);
        let mut rect_known_to_be_opaque = ChunkRectKnownToBeOpaque(first_chunk);
        let background = ChunkBackgroundColor(first_chunk);
        let has_text = ChunkHasText(first_chunk);
        let text_known_to_be_on_opaque_background =
            ChunkTextKnownToBeOnOpaqueBackground(first_chunk);
        debug_assert!(has_text || text_known_to_be_on_opaque_background);
        let mut draws_content = first_chunk.DrawsContent();
        if let Some(visibility_limit) = VisibilityLimit(services, &property_tree_state) {
            intersect_rectf(&mut bounds, visibility_limit);
            if bounds.IsEmpty() {
                draws_content = false;
            }
        }
        intersect_rectf(&mut rect_known_to_be_opaque, bounds);
        let non_composited_scroll_translations = if compositing_type == CompositingType::kOther {
            ChunkNonCompositedScrollTranslation(first_chunk)
                .into_iter()
                .collect()
        } else {
            Vec::new()
        };
        let hit_test_opaqueness = ChunkHitTestOpaqueness(first_chunk);
        let chunks = PaintChunkSubset::from_first(artifact, first_chunk_index);
        Self {
            chunks_: chunks,
            property_tree_state_: property_tree_state,
            non_composited_scroll_translations_: non_composited_scroll_translations,
            bounds_: bounds,
            rect_known_to_be_opaque_: rect_known_to_be_opaque,
            opaque_solid_color_layers_only: services.features.opaque_solid_color_layers_only,
            solid_color_chunk_index_: if background.is_solid_color {
                0
            } else {
                K_NOT_FOUND
            },
            offset_of_decomposited_transforms_: Vector2dF::default(),
            cc_layer_: None,
            content_layer_client_: None,
            change_of_decomposited_transforms_: PaintPropertyChange::Unchanged,
            compositing_type_: compositing_type,
            hit_test_opaqueness_: hit_test_opaqueness,
            merged_across_compositing_boundary_count_: 0,
            canvas_child_id_: canvas_child_id,
            has_text_: has_text,
            draws_content_: draws_content,
            text_known_to_be_on_opaque_background_: text_known_to_be_on_opaque_background,
            has_decomposited_blend_mode_: false,
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:47-72.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:140-145.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:201-208.
    pub fn Bounds(&self) -> (Vector2dF, Size) {
        PendingLayerBounds(
            self.bounds_,
            self.rect_known_to_be_opaque_,
            self.IsSolidColor(),
        )
    }
    pub fn BoundsForTesting(&self) -> &RectF {
        &self.bounds_
    }
    pub fn RectKnownToBeOpaque(&self) -> &RectF {
        &self.rect_known_to_be_opaque_
    }
    pub fn TextKnownToBeOnOpaqueBackground(&self) -> bool {
        self.text_known_to_be_on_opaque_background_
    }
    pub fn Chunks(&self) -> &PaintChunkSubset {
        &self.chunks_
    }
    pub fn GetPropertyTreeState(&self) -> PropertyTreeState {
        self.property_tree_state_.clone()
    }
    pub fn OffsetOfDecompositedTransforms(&self) -> &Vector2dF {
        &self.offset_of_decomposited_transforms_
    }
    pub fn ChangeOfDecompositedTransforms(&self) -> PaintPropertyChange {
        self.change_of_decomposited_transforms_
    }
    pub fn GetCompositingType(&self) -> CompositingType {
        self.compositing_type_
    }
    pub fn GetHitTestOpaqueness(&self) -> HitTestOpaqueness {
        self.hit_test_opaqueness_
    }
    pub fn HasText(&self) -> bool {
        self.has_text_
    }
    pub fn ForceDrawsContent(&mut self) {
        self.draws_content_ = true;
    }
    pub fn DrawsContent(&self) -> bool {
        self.draws_content_
    }
    pub fn IsSolidColor(&self) -> bool {
        self.solid_color_chunk_index_ != K_NOT_FOUND
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:247.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:740-761.
    pub fn UsesSolidColorLayer(&self) -> bool {
        if !self.IsSolidColor() {
            return false;
        }
        if self
            .property_tree_state_
            .EffectRequiresCompositingForBackdropFilterMask()
        {
            return false;
        }
        if self
            .property_tree_state_
            .EffectRequiresCompositingForCanvasChild()
        {
            return false;
        }
        if self.opaque_solid_color_layers_only && self.GetSolidColor().alpha != 1.0 {
            return false;
        }
        true
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:248.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:763-767.
    pub fn GetSolidColor(&self) -> ::compositor_values::color4f::Color4f {
        assert_ne!(self.solid_color_chunk_index_, K_NOT_FOUND);
        let access = ::paint::artifact::artifact_access();
        let background =
            ChunkBackgroundColor(self.chunks_.chunk(&access, self.solid_color_chunk_index_));
        debug_assert!(background.is_solid_color);
        background.color
    }
    pub fn MergedAcrossCompositingBoundaryCount(&self) -> i32 {
        self.merged_across_compositing_boundary_count_
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:96.
    pub fn CanvasChildId(&self) -> DomNodeId {
        self.canvas_child_id_
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:76-79.
    pub fn SetCompositingTypeToOverlap(&mut self) {
        debug_assert_eq!(self.compositing_type_, CompositingType::kOther);
        self.compositing_type_ = CompositingType::kOverlap;
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:81-83.
    pub fn SetPaintArtifact(&mut self, artifact: Arc<PaintArtifact>) {
        self.chunks_.set_artifact(artifact);
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:85-94.
    pub fn GetCanvasChildPaintRecord(
        &self,
        c: &LayerContext<'_>,
        services: &MainPaintServices,
    ) -> Option<super::paint_artifact_compositor::CanvasChildPaintRecord> {
        self.content_layer_client_
            .as_ref()
            .and_then(|client| client.GetCanvasChildPaintRecord(c, services))
    }
    pub fn canvas_child_paint_state(
        &self,
    ) -> Option<super::content_layer_client_impl::CanvasStateRead<'_>> {
        self.content_layer_client_.as_ref().and_then(
            super::content_layer_client_impl::ContentLayerClientRef::canvas_child_paint_state,
        )
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:128;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:187-189.
    pub fn FirstPaintChunk<'a>(&'a self, access: &'a ArtifactAccess) -> &'a PaintChunk {
        self.chunks_.chunk(access, 0)
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:129;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:191-193.
    pub fn FirstDisplayItem<'a>(&'a self, access: &'a ArtifactAccess) -> &'a DisplayItem {
        ChunkFirstDisplayItem(self.FirstPaintChunk(access), access, self.chunks_.artifact())
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:137-138;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:153-161.
    pub fn DebugName(&self) -> String {
        ArtifactClientDebugName(self.chunks_.artifact(), ChunkClientId(self.FirstPaintChunk(&::paint::artifact::artifact_access())))
    }
    pub fn OwnerNodeId(&self) -> DomNodeId {
        ArtifactClientOwnerNodeId(self.chunks_.artifact(), ChunkClientId(self.FirstPaintChunk(&::paint::artifact::artifact_access())))
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:136;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:134-150.
    pub fn ToJSON(&self) -> PendingLayerJson {
        PendingLayerJson {
            debug_name: self.DebugName(),
            bounds: self.bounds_,
            rect_known_to_be_opaque: self.rect_known_to_be_opaque_,
            text_known_to_be_on_opaque_background: self.text_known_to_be_on_opaque_background_,
            property_tree_state: self.property_tree_state_.ToDebugString(),
            offset_of_decomposited_transforms: self.offset_of_decomposited_transforms_,
            paint_chunks: self.chunks_.to_debug_json(),
            draws_content: self.DrawsContent(),
            is_solid_color: self.IsSolidColor(),
            hit_test_opaqueness: HitTestOpaquenessToString(self.hit_test_opaqueness_).into(),
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:131;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:195-206.
    pub fn Matches(&self, old_pending_layer: &Self) -> bool {
        if self.ChunkRequiresOwnLayer() != old_pending_layer.ChunkRequiresOwnLayer() {
            return false;
        }
        if self.ChunkRequiresOwnLayer()
            && self.compositing_type_ != old_pending_layer.compositing_type_
        {
            return false;
        }
        self.FirstPaintChunk(&::paint::artifact::artifact_access())
            .Matches(old_pending_layer.FirstPaintChunk(&::paint::artifact::artifact_access()))
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:147-159.
    pub fn ChunkRequiresOwnLayer(&self) -> bool {
        let result = RequiresOwnLayer(self.compositing_type_);
        #[cfg(debug_assertions)]
        if result {
            debug_assert!(self.content_layer_client_.is_none());
            debug_assert_eq!(self.chunks_.len(), 1);
        } else {
            debug_assert!(self.cc_layer_.is_none() || self.UsesSolidColorLayer());
            debug_assert!(self.chunks_.len() >= 1);
        }
        result
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:74;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:926-929.
    pub fn HasVideo(&self) -> bool {
        self.chunks_.len() == 1
            && (self.FirstPaintChunk(&::paint::artifact::artifact_access()).size() as usize) == 1
            && ChunkFirstDisplayItemIsForeignLayerVideo(self.FirstPaintChunk(&::paint::artifact::artifact_access()), self.chunks_.artifact())
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:133-134.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:491-500.
    pub fn ScrollTranslationForScrollHitTestLayer(&self) -> TransformPaintPropertyNode {
        debug_assert_eq!(self.compositing_type_, CompositingType::kScrollHitTestLayer);
        debug_assert_eq!(self.chunks_.len(), 1);
        let scroll_translation = ChunkNonCompositedScrollTranslation(self.FirstPaintChunk(&::paint::artifact::artifact_access()))
            .expect("scroll hit-test PaintChunk must retain its scroll translation");
        debug_assert!(scroll_translation.HasScrollNode());
        scroll_translation
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:162-163.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:523-625.
    pub fn DecompositeTransforms(pending_layers: &mut [Self]) {
        // Which Paint transform nodes may be folded into pending-layer
        // geometry, decided before any layer is changed.
        let mut can_be_decomposited: HashMap<TransformPaintPropertyNode, bool> = HashMap::new();
        let mut clips_and_effects_seen: HashSet<usize> = HashSet::new();
        fn MarkNotDecompositable(
            decisions: &mut HashMap<TransformPaintPropertyNode, bool>,
            mut node: TransformPaintPropertyNode,
        ) {
            loop {
                if node.IsRoot() {
                    break;
                }
                match decisions.insert(node.clone(), false) {
                    Some(false) => break,
                    Some(true) | None => {}
                }
                let Some(parent) = node.UnaliasedParent() else {
                    break;
                };
                node = parent;
            }
        }
        for pending_layer in pending_layers.iter() {
            let mut node = pending_layer.property_tree_state_.TransformNode();
            while !node.IsRoot() && !can_be_decomposited.contains_key(&node) {
                if !node.IsIdentityOr2dTranslation()
                    || node.HasScrollNode()
                    || node.HasDirectCompositingReasonsOtherThan3dTransform()
                    || !node.FlattensInheritedTransformSameAsParent()
                    || !node.BackfaceVisibilitySameAsParent()
                {
                    MarkNotDecompositable(&mut can_be_decomposited, node.clone());
                    break;
                }
                debug_assert!(!node.HasStickyConstraint());
                debug_assert!(!node.HasAnchorPositionScrollData());
                debug_assert!(!node.IsAffectedByOuterViewportBoundsDelta());
                can_be_decomposited.insert(node.clone(), true);
                node = node.ParentUnalias();
            }

            let mut clip = pending_layer.property_tree_state_.ClipNode();
            while !clip.IsRoot() && !clips_and_effects_seen.contains(&clip.Identity()) {
                clips_and_effects_seen.insert(clip.Identity());
                MarkNotDecompositable(&mut can_be_decomposited, clip.LocalTransformSpaceUnalias());
                clip = clip.ParentUnalias();
            }
            let mut effect = pending_layer.property_tree_state_.EffectNode();
            while !effect.IsRoot() && !clips_and_effects_seen.contains(&effect.Identity()) {
                clips_and_effects_seen.insert(effect.Identity());
                MarkNotDecompositable(
                    &mut can_be_decomposited,
                    effect.LocalTransformSpaceUnalias(),
                );
                effect = effect.ParentUnalias();
            }
            if pending_layer.compositing_type_ == CompositingType::kScrollHitTestLayer {
                MarkNotDecompositable(
                    &mut can_be_decomposited,
                    pending_layer.ScrollTranslationForScrollHitTestLayer(),
                );
            }
        }

        for pending_layer in pending_layers.iter_mut() {
            let mut transform = pending_layer.property_tree_state_.TransformNode();
            while !transform.IsRoot()
                && *can_be_decomposited
                    .get(&transform)
                    .expect("every visited transform has a decomposition decision")
            {
                pending_layer.offset_of_decomposited_transforms_ += transform.Get2dTranslation();
                pending_layer.change_of_decomposited_transforms_ = pending_layer
                    .change_of_decomposited_transforms_
                    .max(transform.NodeChanged());
                transform = transform.ParentUnalias();
            }
            pending_layer.property_tree_state_.SetTransformNode(transform);
            let offset = pending_layer.offset_of_decomposited_transforms_;
            pending_layer.bounds_.Offset(offset.x(), offset.y());
            pending_layer.rect_known_to_be_opaque_.Offset(offset.x(), offset.y());
        }
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:165-176.
    pub fn CcLayer(&self) -> LayerRef {
        if let Some(client) = self.content_layer_client_.as_ref() {
            return client.LayerRef();
        }
        self.cc_layer_
            .as_ref()
            .expect("layerization must establish a canonical cc::Layer")
            .clone()
    }

    pub fn GetContentLayerClient(
        &self,
    ) -> Option<&super::content_layer_client_impl::ContentLayerClientRef> {
        self.content_layer_client_.as_ref()
    }
    /// Rust finalization of the source Member<ContentLayerClientImpl>. Consumes
    /// this owner slot and runs ClearClient at final release with live context.
    pub fn ReleaseContentLayerClient(&mut self, c: &mut LayerContext<'_>) {
        if let Some(client) = self.content_layer_client_.take() {
            client.Release(c);
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:235-243.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:627-739.
    fn UpdateForeignLayer(&mut self, c: &mut LayerContext<'_>) {
        debug_assert_eq!(self.compositing_type_, CompositingType::kForeignLayer);
        debug_assert!(!ChunkHasHitTestData(self.FirstPaintChunk(&::paint::artifact::artifact_access())));
        let access = ::paint::artifact::artifact_access();
        let item = self.FirstDisplayItem(&access);
        let visual_rect = ForeignLayerVisualRect(item);
        let layer_offset = Vector2dF::new(visual_rect.x(), visual_rect.y());
        let remote_frame = matches!(DisplayItemGetType(item), ArtifactDisplayItemType::ForeignLayerRemoteFrame);
        let foreign_layer = DisplayItemForeignLayer(item);
        let video_style = if self.HasVideo() {
            Some(
                ForeignVideoPresentationStyle(item)
                    .expect("video item retains its element style"),
            )
        } else {
            None
        };
        // The item borrow ends here; this is the original resident layer Rc.
        self.cc_layer_ = Some(foreign_layer);
        let layer = self
            .cc_layer_
            .as_ref()
            .expect("foreign display item supplies its resident layer");
        // Both painters record the pixel-snapped bounds. Apply them once
        // the resident layer's LayerContext is available.
        if let Some((filter_quality, dynamic_range_limit)) = video_style {
            layer.SetFilterQuality(filter_quality, c);
            layer.SetDynamicRangeLimit(dynamic_range_limit, c);
        }
        if remote_frame || video_style.is_some() {
            layer.SetBounds(
                Size::new(
                    visual_rect.width().round().max(0.0) as i32,
                    visual_rect.height().round().max(0.0) as i32,
                ),
                c,
            );
        }
        layer.SetOffsetToTransformParent(layer_offset + self.offset_of_decomposited_transforms_, c);
    }

    fn UpdateScrollHitTestLayer(
        &mut self,
        old_pending_layer: Option<&mut Self>,
        c: &mut LayerContext<'_>,
    ) {
        debug_assert_eq!(self.compositing_type_, CompositingType::kScrollHitTestLayer);
        debug_assert_eq!(
            self.offset_of_decomposited_transforms_,
            Vector2dF::default()
        );
        let scroll_node = self.ScrollTranslationForScrollHitTestLayer();
        debug_assert!(self.cc_layer_.is_none());
        if let Some(old) = old_pending_layer {
            self.cc_layer_ = old.cc_layer_.take();
        }
        let element = scroll_node.ScrollCompositorElementId();
        if let Some(layer) = self.cc_layer_.as_ref() {
            debug_assert_eq!(layer.element_id(c), element);
        } else {
            let layer = Layer::Create(c.Services());
            layer.SetElementId(element, c);
            self.cc_layer_ = Some(layer);
        }
        let layer = self.cc_layer_.as_ref().unwrap();
        layer.SetHitTestOpaqueness(self.hit_test_opaqueness_, c);
        let container = scroll_node.ScrollContainerRect();
        layer.SetOffsetToTransformParent(Vector2dF::new(container.x() as f32, container.y() as f32), c);
        layer.SetBounds(container.size(), c);
        if scroll_node.NodeChanged() != PaintPropertyChange::Unchanged {
            layer.SetNeedsPushProperties(Layer::kChangedAllProperties, c);
            layer.SetNeedsCommit(c);
        }
    }

    fn UpdateScrollbarLayer(
        &mut self,
        old_pending_layer: Option<&mut Self>,
        c: &mut LayerContext<'_>,
    ) {
        debug_assert_eq!(self.compositing_type_, CompositingType::kScrollbarLayer);
        let access = ::paint::artifact::artifact_access();
        let item = self.FirstDisplayItem(&access);
        debug_assert!(DisplayItemIsScrollbar(item));
        let old_layer = old_pending_layer.and_then(|old| old.cc_layer_.take());
        let layer =
            CreateOrReuseScrollbarLayer(item, old_layer, self.offset_of_decomposited_transforms_, c);
        debug_assert!(self.cc_layer_.is_none());
        self.cc_layer_ = Some(layer);
    }

    fn UpdateContentLayer(
        &mut self,
        old_pending_layer: Option<&mut Self>,
        property_state_for_paint: PropertyTreeState,
        tracks_raster_invalidations: bool,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) {
        debug_assert!(!self.ChunkRequiresOwnLayer());
        debug_assert!(self.cc_layer_.is_none());
        debug_assert!(self.content_layer_client_.is_none());
        debug_assert!(!self.UsesSolidColorLayer());
        if let Some(old) = old_pending_layer {
            self.content_layer_client_ = old.content_layer_client_.take();
        }
        let mut client = self.content_layer_client_.take().unwrap_or_else(|| {
            let mut client =
                super::content_layer_client_impl::ContentLayerClientRef::new(c, services);
            client.SetTracksRasterInvalidations(tracks_raster_invalidations);
            client
        });
        client.UpdateCcPictureLayer(self, property_state_for_paint, c, services);
        self.content_layer_client_ = Some(client);
    }

    fn UpdateSolidColorLayer(
        &mut self,
        old_pending_layer: Option<&mut Self>,
        c: &mut LayerContext<'_>,
    ) {
        debug_assert!(!self.ChunkRequiresOwnLayer());
        debug_assert!(self.cc_layer_.is_none());
        debug_assert!(self.content_layer_client_.is_none());
        debug_assert!(self.UsesSolidColorLayer());
        if let Some(old) = old_pending_layer {
            self.cc_layer_ = old.cc_layer_.take();
        }
        if self.cc_layer_.is_none() {
            self.cc_layer_ = Some(crate::cc::layers::solid_color_layer::SolidColorLayer::Create(c.Services()));
        }
        let (layer_offset, layer_bounds) = self.Bounds();
        if browser_tracing::enabled() {
            browser_tracing::instant(
                "compositor.layerize",
                "Layerize.SolidColorLayer",
                &[
                    ("alpha", f64::from(self.GetSolidColor().alpha)),
                    ("bounds_width", f64::from(layer_bounds.width())),
                    ("bounds_height", f64::from(layer_bounds.height())),
                    ("offset_x", f64::from(layer_offset.x())),
                    ("offset_y", f64::from(layer_offset.y())),
                    ("chunks", self.chunks_.len() as f64),
                ],
            );
        }
        let layer = self.cc_layer_.as_ref().unwrap();
        layer.SetOffsetToTransformParent(layer_offset, c);
        layer.SetBounds(layer_bounds, c);
        layer.SetHitTestOpaqueness(self.hit_test_opaqueness_, c);
        layer.SetBackgroundColor(self.GetSolidColor(), c);
        layer.SetIsDrawable(self.draws_content_, c);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:178-193.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:769-857.
    pub fn UpdateCompositedLayer(
        &mut self,
        mut old_pending_layer: Option<&mut Self>,
        property_state_for_paint: PropertyTreeState,
        layer_selection: &mut LayerSelection,
        tracks_raster_invalidations: bool,
        layer_tree_host: Option<MainLayerHostId>,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) {
        self.non_composited_scroll_translations_.clear();
        match self.compositing_type_ {
            CompositingType::kForeignLayer => self.UpdateForeignLayer(c),
            CompositingType::kScrollHitTestLayer => {
                self.UpdateScrollHitTestLayer(old_pending_layer.as_deref_mut(), c)
            }
            CompositingType::kScrollbarLayer => {
                self.UpdateScrollbarLayer(old_pending_layer.as_deref_mut(), c)
            }
            _ => {
                debug_assert!(!self.ChunkRequiresOwnLayer());
                if self.UsesSolidColorLayer() {
                    self.UpdateSolidColorLayer(old_pending_layer.as_deref_mut(), c);
                } else {
                    self.UpdateContentLayer(
                        old_pending_layer.as_deref_mut(),
                        property_state_for_paint,
                        tracks_raster_invalidations,
                        c,
                        services,
                    );
                }
            }
        }
        let layer = self.CcLayer();
        layer.SetLayerTreeHost(layer_tree_host, c);
        self.UpdateLayerProperties(layer_selection, false, c, services);
        if !layer.subtree_property_changed(c)
            && self.PropertyTreeStateChanged(old_pending_layer.as_deref())
        {
            layer.SetSubtreePropertyChanged(c);
        }
    }

    pub fn UpdateCompositedLayerForRepaint(
        &mut self,
        repainted_artifact: Arc<PaintArtifact>,
        property_state_for_paint: PropertyTreeState,
        layer_selection: &mut LayerSelection,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) {
        debug_assert_eq!(
            ArtifactPaintChunkCount(self.chunks_.artifact()),
            ArtifactPaintChunkCount(&repainted_artifact)
        );
        let mut trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.UpdateCompositedLayerForRepaint",
        );
        self.SetPaintArtifact(repainted_artifact);
        let chunks_unchanged = (0..self.chunks_.len())
            .all(|index| self.chunks_.chunk(&::paint::artifact::artifact_access(), index).is_moved_from_cached_subsequence);
        trace.set("chunks", self.chunks_.len() as f64);
        trace.set("chunks_unchanged", chunks_unchanged as u8 as f64);
        if !self.ChunkRequiresOwnLayer() {
            if self.UsesSolidColorLayer() {
                let layer = self
                    .cc_layer_
                    .as_ref()
                    .expect("solid-color repaint requires its resident layer");
                if !chunks_unchanged {
                    layer.SetBackgroundColor(self.GetSolidColor(), c);
                }
            } else {
                let mut client = self
                    .content_layer_client_
                    .take()
                    .expect("content repaint requires its resident client");
                if chunks_unchanged {
                    client.SetOldPaintArtifact(Arc::clone(self.chunks_.artifact()));
                } else {
                    client.UpdateCcPictureLayer(self, property_state_for_paint, c, services);
                }
                self.content_layer_client_ = Some(client);
            }
        }
        self.UpdateLayerProperties(layer_selection, chunks_unchanged, c, services);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:245.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:866-874.
    fn UpdateLayerProperties(
        &self,
        layer_selection: &mut LayerSelection,
        selection_only: bool,
        c: &mut LayerContext<'_>,
        services: &MainPaintServices,
    ) {
        if self.compositing_type_ == CompositingType::kForeignLayer {
            return;
        }
        let _trace = browser_tracing::span(
            "compositor.layerize",
            "Compositor.Layerize.UpdateLayerProperties",
        );
        let layer = self.CcLayer();
        super::paint_chunks_to_cc_layer::UpdateLayerProperties(
            &layer,
            &self.property_tree_state_,
            &self.chunks_,
            layer_selection,
            selection_only,
            c,
            services,
        );
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:121-126.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:229-231.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:114-132.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:167-185.
    pub fn Upcast(&mut self, new_state: &PropertyTreeState, services: &MainPaintServices) {
        debug_assert!(!self.ChunkRequiresOwnLayer());
        debug_assert!(new_state.EffectUnaliasedParentSameAs(&self.property_tree_state_));
        let mapped_bounds = MapLocalToAncestorVisualRect(
            services,
            &self.property_tree_state_,
            new_state,
            self.bounds_,
        );
        let rect_known_to_be_opaque =
            self.MapRectKnownToBeOpaque(new_state, mapped_bounds, services);
        self.rect_known_to_be_opaque_ = rect_known_to_be_opaque;
        self.bounds_ = mapped_bounds.rect;
        let has_non_source_over_blend =
            self.property_tree_state_.EffectBlendMode() != BlendMode::kSrcOver;
        self.property_tree_state_ = new_state.clone();
        self.has_decomposited_blend_mode_ |= has_non_source_over_blend;
        self.solid_color_chunk_index_ = K_NOT_FOUND;
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:114-132.
    fn MapRectKnownToBeOpaque(
        &self,
        new_state: &PropertyTreeState,
        mapped_layer_bounds: PendingMappedVisualRect,
        services: &MainPaintServices,
    ) -> RectF {
        if !mapped_layer_bounds.is_tight || self.rect_known_to_be_opaque_.IsEmpty() {
            return RectF::default();
        }
        if self.rect_known_to_be_opaque_ == self.bounds_ {
            return mapped_layer_bounds.rect;
        }
        let mut mapped_opaque = MapLocalToAncestorVisualRect(
            services,
            &self.property_tree_state_,
            new_state,
            self.rect_known_to_be_opaque_,
        );
        intersect_rectf(&mut mapped_opaque.rect, mapped_layer_bounds.rect);
        debug_assert!(mapped_opaque.is_tight);
        mapped_opaque.rect
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:444-489.
    fn CanUpcastWith(
        &self,
        guest: &Self,
        guest_state: &PropertyTreeState,
        merge_fixed_layers: bool,
        merge_sticky_layers: bool,
        is_composited_scroll: &mut dyn FnMut(&TransformPaintPropertyNode) -> bool,
    ) -> Option<PendingUpcastResult<PropertyTreeState>> {
        if RequiresOwnLayer(self.compositing_type_) || RequiresOwnLayer(guest.compositing_type_) {
            return None;
        }
        if !self.property_tree_state_.SameEffectNode(guest_state) {
            return None;
        }
        let result = self.property_tree_state_.CanUpcastWith(
            guest_state,
            merge_fixed_layers,
            merge_sticky_layers,
            is_composited_scroll,
        )?;
        let home_scroll = self.property_tree_state_.NearestScrollTranslationNode();
        let guest_scroll = guest_state.NearestScrollTranslationNode();
        if home_scroll == guest_scroll {
            return Some(result);
        }
        let lca_scroll = result.upcasted_state.NearestScrollTranslationNode();
        if (guest_scroll == lca_scroll
            || self.non_composited_scroll_translations_.contains(&guest_scroll))
            && (home_scroll == lca_scroll
                || guest.non_composited_scroll_translations_.contains(&home_scroll))
        {
            return Some(result);
        }
        None
    }

    pub fn CanMergeWithDecompositedBlendMode(
        &self,
        guest: &Self,
        upcast_state: &PropertyTreeState,
        merge_fixed_layers: bool,
        merge_sticky_layers: bool,
        is_composited_scroll: &mut dyn FnMut(&TransformPaintPropertyNode) -> bool,
        services: &MainPaintServices,
    ) -> bool {
        let _ = services;
        self.CanUpcastWith(
            guest,
            upcast_state,
            merge_fixed_layers,
            merge_sticky_layers,
            is_composited_scroll,
        )
        .is_some()
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:101-119;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:217-227;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:204-442.
    pub fn Merge(
        &mut self,
        guest: &Self,
        lcd_text_preference: LcdTextPreference,
        device_pixel_ratio: f32,
        is_composited_scroll: &mut dyn FnMut(&TransformPaintPropertyNode) -> bool,
        services: &MainPaintServices,
    ) -> MergeResult {
        const K_MERGE_SPARSITY_AREA_TOLERANCE: f32 = 10_000.0;
        debug_assert!(Arc::ptr_eq(self.chunks_.artifact(), guest.chunks_.artifact()));
        if self.canvas_child_id_ != guest.canvas_child_id_ {
            return MergeResult::default();
        }
        let merge_fixed = services.features.merge_fixed_layers;
        let merge_sticky = services.features.merge_sticky_layers;
        let mut force_merge = self.canvas_child_id_ != InvalidDomNodeId();
        let upcast = self.CanUpcastWith(
            guest,
            &guest.property_tree_state_,
            merge_fixed,
            merge_sticky,
            is_composited_scroll,
        );
        let PendingUpcastResult {
            upcasted_state: merged_state,
            scroll_range_dependent,
        } = match upcast {
            Some(result) => result,
            None if force_merge => PendingUpcastResult {
                upcasted_state: self.property_tree_state_.clone(),
                scroll_range_dependent: false,
            },
            None => return MergeResult::default(),
        };
        let home_solid_alpha_is_solid = self.IsSolidColor();
        let guest_is_solid = guest.IsSolidColor();
        let guest_solid_alpha = guest.IsSolidColor().then(|| guest.GetSolidColor().alpha);
        let merged_visibility_limit = VisibilityLimit(services, &merged_state);

        let merged_bounds;
        let merged_opaque;
        let merged_text_on_opaque;
        let merged_solid_color_chunk_index;
        let merged_hit_test_opaqueness;
        if !guest.has_decomposited_blend_mode_
            && merged_visibility_limit == Some(self.bounds_)
            && merged_state == self.property_tree_state_
            && self.rect_known_to_be_opaque_ == self.bounds_
        {
            merged_bounds = self.bounds_;
            merged_opaque = self.bounds_;
            merged_text_on_opaque = true;
            merged_solid_color_chunk_index = if guest.draws_content_ {
                None
            } else {
                home_solid_alpha_is_solid.then_some(self.solid_color_chunk_index_)
            };
            merged_hit_test_opaqueness = UnionHitTestOpaqueness(
                ToRoundedRect(self.bounds_),
                self.hit_test_opaqueness_,
                ToRoundedRect(guest.bounds_),
                guest.hit_test_opaqueness_,
            );
        } else {
            let mut new_home_bounds = MapLocalToAncestorVisualRect(
                services,
                &self.property_tree_state_,
                &merged_state,
                self.bounds_,
            );
            let mut new_guest_bounds = MapLocalToAncestorVisualRect(
                services,
                &guest.property_tree_state_,
                &merged_state,
                guest.bounds_,
            );
            if let Some(limit) = merged_visibility_limit {
                intersect_rectf(&mut new_home_bounds.rect, limit);
                intersect_rectf(&mut new_guest_bounds.rect, limit);
            }
            let mut bounds = UnionRects(new_home_bounds.rect, new_guest_bounds.rect);
            if guest.has_decomposited_blend_mode_ {
                force_merge = true;
            }

            let mut opaque = RectF::default();
            let mut text_on_opaque = false;
            let mut solid_color_chunk_index = None;
            if !force_merge {
                let sum_area = new_home_bounds.rect.width() * new_home_bounds.rect.height()
                    + new_guest_bounds.rect.width() * new_guest_bounds.rect.height();
                let tolerance =
                    K_MERGE_SPARSITY_AREA_TOLERANCE * device_pixel_ratio * device_pixel_ratio;
                if bounds.width() * bounds.height() - sum_area > tolerance {
                    return MergeResult::default();
                }
                let home_opaque =
                    self.MapRectKnownToBeOpaque(&merged_state, new_home_bounds, services);
                let guest_opaque =
                    guest.MapRectKnownToBeOpaque(&merged_state, new_guest_bounds, services);
                opaque = MaximumCoveredRect(home_opaque, guest_opaque);
                text_on_opaque = self.text_known_to_be_on_opaque_background_;
                if self.text_known_to_be_on_opaque_background_
                    != guest.text_known_to_be_on_opaque_background_
                {
                    if !self.text_known_to_be_on_opaque_background_ {
                        if opaque.Contains(&new_home_bounds.rect) {
                            text_on_opaque = true;
                        }
                    } else if !guest.text_known_to_be_on_opaque_background_
                        && !opaque.Contains(&new_guest_bounds.rect)
                    {
                        text_on_opaque = false;
                    }
                }
                if lcd_text_preference == LcdTextPreference::kStronglyPreferred && !text_on_opaque
                {
                    if self.has_text_ && self.text_known_to_be_on_opaque_background_ {
                        return MergeResult::default();
                    }
                    if guest.has_text_ && guest.text_known_to_be_on_opaque_background_ {
                        return MergeResult::default();
                    }
                }
                if home_solid_alpha_is_solid
                    && new_home_bounds.is_tight
                    && !guest.draws_content_
                    && new_home_bounds.rect == bounds
                {
                    solid_color_chunk_index = Some(self.solid_color_chunk_index_);
                } else if guest_is_solid
                    && new_guest_bounds.is_tight
                    && new_guest_bounds.rect == bounds
                    && (!self.draws_content_ || guest_solid_alpha == Some(1.0))
                {
                    solid_color_chunk_index =
                        Some(self.chunks_.len() + guest.solid_color_chunk_index_);
                }
                if !self
                    .property_tree_state_
                    .SameNearestDirectlyCompositedAncestor(&guest.property_tree_state_)
                {
                    debug_assert!(merge_fixed || merge_sticky);
                    if (home_solid_alpha_is_solid || guest_is_solid)
                        && solid_color_chunk_index.is_none()
                    {
                        return MergeResult::default();
                    }
                }
            }

            let mut home_hit_test_opaqueness = self.hit_test_opaqueness_;
            if home_hit_test_opaqueness == HitTestOpaqueness::kOpaque && !new_home_bounds.is_tight
            {
                home_hit_test_opaqueness = HitTestOpaqueness::kMixed;
            }
            let mut guest_hit_test_opaqueness = guest.hit_test_opaqueness_;
            if guest_hit_test_opaqueness == HitTestOpaqueness::kOpaque
                && !new_guest_bounds.is_tight
            {
                guest_hit_test_opaqueness = HitTestOpaqueness::kMixed;
            }
            merged_hit_test_opaqueness = UnionHitTestOpaqueness(
                ToRoundedRect(new_home_bounds.rect),
                home_hit_test_opaqueness,
                ToRoundedRect(new_guest_bounds.rect),
                guest_hit_test_opaqueness,
            );
            PreserveNearIntegralBounds(&mut bounds);
            PreserveNearIntegralBounds(&mut opaque);
            merged_bounds = bounds;
            merged_opaque = opaque;
            merged_text_on_opaque = text_on_opaque;
            merged_solid_color_chunk_index = solid_color_chunk_index;
        }

        self.chunks_.merge(&guest.chunks_);
        self.bounds_ = merged_bounds;
        if self.property_tree_state_ != merged_state {
            self.property_tree_state_ = merged_state;
        }
        self.draws_content_ |= guest.draws_content_;
        self.rect_known_to_be_opaque_ = merged_opaque;
        self.text_known_to_be_on_opaque_background_ = merged_text_on_opaque;
        self.has_text_ |= guest.has_text_;
        self.solid_color_chunk_index_ = merged_solid_color_chunk_index.unwrap_or(K_NOT_FOUND);
        self.change_of_decomposited_transforms_ = self
            .change_of_decomposited_transforms_
            .max(guest.change_of_decomposited_transforms_);
        self.hit_test_opaqueness_ = merged_hit_test_opaqueness;
        self.non_composited_scroll_translations_
            .extend(guest.non_composited_scroll_translations_.iter().cloned());
        self.merged_across_compositing_boundary_count_ +=
            guest.merged_across_compositing_boundary_count_;
        if !self
            .property_tree_state_
            .SameNearestDirectlyCompositedAncestor(&guest.property_tree_state_)
        {
            assert!(merge_fixed || merge_sticky);
            self.merged_across_compositing_boundary_count_ += 1;
        }
        MergeResult {
            merged: true,
            scroll_range_dependent,
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:233.
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:502-513.
    pub fn PropertyTreeStateChanged(&self, old_pending_layer: Option<&Self>) -> bool {
        if old_pending_layer
            .map(|old| old.property_tree_state_ != self.property_tree_state_)
            .unwrap_or(true)
        {
            return true;
        }
        let change = PaintPropertyChange::ChangedOnlySimpleValues;
        if self.change_of_decomposited_transforms_ >= change {
            return true;
        }
        self.property_tree_state_.ChangedToRoot(change)
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:161;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:515-522.
    pub fn MightOverlap(&self, other: &Self, services: &MainPaintServices) -> bool {
        self.canvas_child_id_ == other.canvas_child_id_
            && MightOverlapForCompositing(
                services,
                self.bounds_,
                &self.property_tree_state_,
                other.bounds_,
                &other.property_tree_state_,
            )
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:199;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:875-924.
    pub fn ComputeBackgroundColor(&self) -> Color4f {
        const K_MIN_BACKGROUND_COLOR_COVERAGE_RATIO: f32 = 0.5;
        let access = ::paint::artifact::artifact_access();
        let min_background_area = K_MIN_BACKGROUND_COLOR_COVERAGE_RATIO
            * self.bounds_.width()
            * self.bounds_.height();
        let mut background_colors: Vec<Color4f> = Vec::with_capacity(4);
        for index in (0..self.chunks_.len()).rev() {
            let chunk = self.chunks_.chunk(&access, index);
            let background = ChunkBackgroundColor(chunk);
            if background.color.alpha == 0.0 || background.area < min_background_area {
                continue;
            }
            let chunk_state = ChunkPropertiesUnalias(chunk);
            let color = if chunk_state.SameEffectNode(&self.property_tree_state_) {
                background.color
            } else if chunk_state.EffectUnaliasedParentSameAs(&self.property_tree_state_)
                && chunk_state.EffectIsOpacityOnly()
            {
                let mut color = background.color;
                color.alpha *= chunk_state.EffectOpacity();
                color
            } else {
                continue;
            };
            background_colors.push(color);
            if color.alpha == 1.0 {
                break;
            }
        }
        let Some(mut background_color) = background_colors.pop() else {
            return Color4f::default();
        };
        for color in background_colors.into_iter().rev() {
            background_color = GetResultingPaintColor(color, background_color);
        }
        background_color
    }
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.h:194-197;
    // Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:858-864.
    pub fn UpdateForRasterInducingScroll(&mut self) {
        if let Some(client) = self.content_layer_client_.as_mut() {
            if client.HasRasterInducingScroll() {
                client.UpdateForRasterInducingScroll(&self.chunks_);
            }
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:163-165.
impl fmt::Display for PendingLayer {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let json = self.ToJSON();
        write!(
            output,
            concat!(
                "{{\n",
                "  \"debug_name\": {},\n",
                "  \"bounds\": [{}, {}, {}, {}],\n",
                "  \"rect_known_to_be_opaque\": [{}, {}, {}, {}],\n",
                "  \"text_known_to_be_on_opaque_background\": {},\n",
                "  \"property_tree_state\": {},\n",
                "  \"offset_of_decomposited_transforms\": [{}, {}],\n",
                "  \"paint_chunks\": {},\n",
                "  \"draws_content\": {},\n",
                "  \"is_solid_color\": {},\n",
                "  \"hit_test_opaqueness\": {}\n",
                "}}"
            ),
            json_string(&json.debug_name),
            json.bounds.x(),
            json.bounds.y(),
            json.bounds.width(),
            json.bounds.height(),
            json.rect_known_to_be_opaque.x(),
            json.rect_known_to_be_opaque.y(),
            json.rect_known_to_be_opaque.width(),
            json.rect_known_to_be_opaque.height(),
            json.text_known_to_be_on_opaque_background,
            json_string(&json.property_tree_state),
            json.offset_of_decomposited_transforms.x(),
            json.offset_of_decomposited_transforms.y(),
            json.paint_chunks,
            json.draws_content,
            json.is_solid_color,
            json_string(&json.hit_test_opaqueness),
        )
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:204-240
// (snap merged bounds that are within 1e-3 of integers).
pub fn PreserveNearIntegralBounds(bounds: &mut RectF) {
    const K_TOLERANCE: f32 = 1e-3;
    let left = bounds.x();
    let top = bounds.y();
    let right = bounds.right();
    let bottom = bounds.bottom();
    if (left.round() - left).abs() <= K_TOLERANCE
        && (top.round() - top).abs() <= K_TOLERANCE
        && (right.round() - right).abs() <= K_TOLERANCE
        && (bottom.round() - bottom).abs() <= K_TOLERANCE
    {
        *bounds = RectF::FromXYWH(
            left.round(),
            top.round(),
            right.round() - left.round(),
            bottom.round() - top.round(),
        );
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/pending_layer.cc:88-112.
pub fn PendingLayerBounds(
    bounds: RectF,
    rect_known_to_be_opaque: RectF,
    is_solid_color: bool,
) -> (Vector2dF, Size) {
    let ceiled_size = Size::new(bounds.width().ceil() as i32, bounds.height().ceil() as i32);
    if is_solid_color {
        return (Vector2dF::new(bounds.x(), bounds.y()), ceiled_size);
    }

    let bounds_with_ceiled_size = RectF::new(
        bounds.origin(),
        SizeF::new(ceiled_size.width() as f32, ceiled_size.height() as f32),
    );
    let enclosing_bounds = ToEnclosingRect(bounds);
    if rect_known_to_be_opaque.Contains(&bounds_with_ceiled_size)
        && !rect_known_to_be_opaque.Contains(&RectF::from(enclosing_bounds))
    {
        return (Vector2dF::new(bounds.x(), bounds.y()), ceiled_size);
    }

    (
        Vector2dF::new(enclosing_bounds.x() as f32, enclosing_bounds.y() as f32),
        enclosing_bounds.size(),
    )
}

fn intersect_rectf(rect: &mut RectF, other: RectF) {
    let left = rect.x().max(other.x());
    let top = rect.y().max(other.y());
    let right = rect.right().min(other.right());
    let bottom = rect.bottom().min(other.bottom());
    *rect = if left >= right || top >= bottom {
        RectF::default()
    } else {
        RectF::FromXYWH(left, top, right - left, bottom - top)
    };
}

fn json_string(value: &str) -> String {
    let mut result = String::with_capacity(value.len() + 2);
    result.push('"');
    for character in value.chars() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\u{08}' => result.push_str("\\b"),
            '\u{0c}' => result.push_str("\\f"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            c if c <= '\u{1f}' => {
                use fmt::Write;
                write!(&mut result, "\\u{:04x}", c as u32).unwrap();
            }
            c => result.push(c),
        }
    }
    result.push('"');
    result
}
