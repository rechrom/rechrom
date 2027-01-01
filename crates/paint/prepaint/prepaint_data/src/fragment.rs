//! Source: third_party/blink/renderer/core/paint/fragment_data.h and
//! fragment_data.cc (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! `PrePaintFragmentData` is the PrePaint half of Chromium's `FragmentData`
//! for one fragment occurrence: the value type of the PrePaint sidecar slot
//! that Layout's per-occurrence paint data holds (WP1a provides the generic
//! slot; layout_base never names this type). It owns that occurrence's
//! `ObjectPaintProperties` and the cached property-tree state, written by
//! PaintPropertyTreeBuilder and CullRectUpdater and read by Paint.
//!
//! Not here: the first-fragment rare fields `layer` (PaintLayer lives on the
//! LayoutObject, WP1b), sticky constraints (Layout publishes them on the
//! paint data), `unique_id` (Layout's property fragment unique id) and
//! `additional_fragments` (one sidecar per occurrence replaces
//! FragmentDataList). `previous_gap_rules` is LayoutBox state, not
//! FragmentData.
//!
//! Replaces, per occurrence, the PaintTreeNode fields `paint_offset` (now in
//! the LOCAL space of the property tree state's transform, Chromium's
//! PaintOffset, not Rechrom's flat accumulated offset), `properties`
//! (LocalBorderBoxProperties), `contents_properties` / `pre_transform`
//! (derived below), `cull_rect` / `self_cull_rect`, and `NodeCache::own_keys`
//! (the present ObjectPaintProperties slots).

use std::sync::Arc;

use foundation::PhysicalOffset;
use paint_input_types::layout_input::Offset;
use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, EffectPaintPropertyNode, PaintPropertyRole, PropertyTreeState,
    TransformPaintPropertyNode,
};
use paint_artifact::property_cell::PropertyAccess;
use paint_artifact::{CullRect, DisplayMaskLayer, PaintRect};

use crate::clients::CarriedClients;
use crate::slots::{ObjectPaintProperties, ObjectPaintPropertySlot};

/// Source: fragment_data.h:205-235 `FragmentData::RareData`, fragment
/// specific fields only.
#[derive(Debug)]
struct RareData {
    paint_properties: Option<Box<ObjectPaintProperties>>,
    /// `TraceablePropertyTreeStateOrAlias local_border_box_properties
    /// {kUninitialized}`: `None` is uninitialized.
    local_border_box_properties: Option<PropertyTreeState>,
    cull_rect: CullRect,
    contents_cull_rect: CullRect,
}

impl Default for RareData {
    fn default() -> Self {
        Self {
            paint_properties: None,
            local_border_box_properties: None,
            cull_rect: DefaultCullRect(),
            contents_cull_rect: DefaultCullRect(),
        }
    }
}

/// Chromium's default-constructed `CullRect()` holds an empty `gfx::Rect`
/// (cull_rect.h), unlike Rechrom's `CullRect::default()`, which is infinite.
fn DefaultCullRect() -> CullRect {
    CullRect::FromRect(PaintRect::default())
}

/// Source: fragment_data.h:30-245 `FragmentData` (paint side). Not `Clone`:
/// one live owner per occurrence, as Chromium's GarbageCollected object.
#[derive(Default)]
pub struct PrePaintFragmentData {
    paint_offset: PhysicalOffset,
    rare_data: Option<Box<RareData>>,
    /// Not Chromium: see `RechromPaintData`.
    rechrom_paint: RechromPaintData,
    /// Not Chromium as one record: see `PrePaintWalkRecord`.
    walk_record: PrePaintWalkRecord,
    /// LayoutBox::previous_gap_geometries_ (layout_box.h), the baseline of
    /// BoxPaintInvalidator::ShouldInvalidateGapDecorations
    /// (box_paint_invalidator.cc:467-510), saved at the end of the box's
    /// invalidation. Kept on the occurrence until Layout publishes the
    /// LayoutBox value to Paint.
    previous_gap_rules: Option<Arc<layout::result::GapRulePaintData>>,
    /// Not Chromium: the DisplayItemClient ids this occurrence carried at
    /// its last visit and its liveness token in PrePaint's committed-client
    /// directory (see `committed_paint_clients`). Chromium's PaintController
    /// holds the client pointers themselves.
    carried_clients: CarriedClients,
    /// The mask-image load state the last property update stored in this
    /// occurrence's Effect node (paint_property_tree_builder.cc UpdateEffect:
    /// a loading mask, or an all-invalid mask under backdrop-filter, paints
    /// nothing). Resolved with the object's SVG mask resources only under
    /// NeedsPaintPropertyUpdate; the context-only and direct opacity paths
    /// read it instead of rebinding the mask layers.
    mask_suppresses_opacity: bool,
}

impl std::fmt::Debug for PrePaintFragmentData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrePaintFragmentData")
            .field("paint_offset", &self.paint_offset)
            .field("rare_data", &self.rare_data)
            .field("rechrom_paint", &self.rechrom_paint)
            .field("walk_record", &self.walk_record)
            .field("previous_gap_rules", &self.previous_gap_rules.is_some())
            .finish()
    }
}

/// The values of this occurrence's last PrePaint visit that the next walk
/// reads to decide whether the occurrence may be skipped and what it must
/// compare against. Chromium keeps the equivalents on its persistent owners:
/// the PhysicalFragment link and LayoutBox location/size (`walked_owner`,
/// `link_offset`, `size`), the PrePaintTreeWalk context the object is
/// entered with (`display_item_fragment`, `fragmentainer`), PaintLayer
/// existence (`is_paint_layer`), and its ObjectPaintProperties nodes, whose
/// changes propagate through `force_subtree_update_reasons`
/// (pre_paint_tree_walk.cc:398-450). `child_context_digest` fingerprints the
/// PaintPropertyTreeBuilderFragmentContext the visit handed its children
/// (NeedsTreeBuilderContextUpdate's "context changed"): a child whose parent
/// hands it a context with the same digest may keep its FragmentData.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PrePaintWalkRecord {
    /// The document walk that consumed this occurrence's flags. Zero
    /// means the occurrence has no committed visit yet.
    pub last_walk: u64,
    /// The PhysicalFragment (or FragmentItem and its container) address the
    /// visit walked; compared, never dereferenced.
    pub walked_owner: (usize, usize),
    pub link_offset: Offset,
    pub size: foundation::LayoutSize,
    pub display_item_fragment: u32,
    pub fragmentainer: u64,
    pub is_paint_layer: bool,
    /// The visit stored PaintLayer cull rects on this FragmentData
    /// (CullRectUpdater::SetFragmentCullRects); otherwise the cull rects are
    /// RechromPaintData's non-layer rects or the paint parent's.
    pub layer_cull_rects: bool,
    /// The entire subtree reads its paint parent's cull rect. None of
    /// its fragments owns layer rects or maps the rect to another space.
    pub subtree_inherits_cull: bool,
    /// Only these branches can need a post-walk repair of the effect
    /// inherited by an out-of-flow box from its logical ancestor.
    pub subtree_has_out_of_flow: bool,
    /// The builder's own non-unit opacity (the opacity Effect it applies).
    pub applies_opacity: bool,
    /// CullRectUpdater::ShouldUseInfiniteCullRect's ObjectPaintProperties
    /// inputs of the visit (filter moving pixels, perspective, active
    /// transform animation, non-composited transform).
    pub cull_decision_inputs: [bool; 4],
    /// The digest of the context without its contents cull rect.
    pub child_context_digest: u64,
    /// The contents cull rect the visit handed its children (None is
    /// infinite). Kept apart from `child_context_digest`: a change of only
    /// this value is CullRectUpdater's force_update_children
    /// (cull_rect_updater.cc:393-435), which updates the descendants' cull
    /// rects without a paint property update.
    pub child_cull: Option<PaintRect>,
}

/// Not Chromium. The paint values PrePaint resolves for an occurrence beside
/// Chromium's FragmentData, in the occurrence's LOCAL property space, which
/// the painters read instead of resolving them again:
/// - `paints_outline` and the united `outline_rects` of an inline
///   continuation outline group (PrepareOutlines), until Layout exposes
///   LayoutInline::OutlineRects over every FragmentItem of the inline;
/// - the resolved `mask_layers` and the unenclosed MaskClip source rect
///   (`mask_clip_rect`), so the painters do not resolve the SVG mask shaders
///   again;
/// - the cull rects PrePaint computed for an object without a PaintLayer
///   when they differ from its paint parent's contents cull rect
///   (`non_layer_cull_rects`): Chromium derives those at paint time
///   (PaintInfo::GetCullRect, adjusted by ScopedPaintState); Rechrom's builder
///   maps them with CullRectUpdater's expansion and hysteresis and its
///   infinite-cull decisions, which the paint walk does not repeat;
/// - `fixed_background_acts_as_scroll` (a non-root ancestor-or-self has a
///   CSS transform or will-change: transform, so background-attachment:
///   fixed behaves as scroll) and, for a composited fixed background, the
///   frame viewport transform it paints in (`fixed_background_transform`).
#[derive(Default)]
pub struct RechromPaintData {
    /// Whether the object paints its outline (false for every occurrence of
    /// an inline continuation group but the one painting the united outline).
    pub paints_outline: bool,
    pub fixed_background_acts_as_scroll: bool,
    rare: Option<Box<RechromPaintRareData>>,
}

/// The rarely present `RechromPaintData` values.
#[derive(Default)]
pub struct RechromPaintRareData {
    /// The LayoutView transform the composited fixed background paints in.
    pub fixed_background_transform: Option<Arc<TransformPaintPropertyNode>>,
    /// (cull rect, contents cull rect) of an object without a PaintLayer
    /// whose rects differ from its paint parent's contents cull rect; None
    /// is infinite. CullRectUpdater maps them through the property nodes, in
    /// the LocalBorderBox (cull rect) and contents (contents cull rect)
    /// transform spaces, as FragmentData::GetCullRect.
    pub non_layer_cull_rects: Option<(Option<PaintRect>, Option<PaintRect>)>,
    /// The united outline rects of an inline continuation group, LOCAL to
    /// the painting occurrence's LocalBorderBox transform (each occurrence's
    /// rects at its exact local paint offset).
    pub outline_rects: Option<Arc<[PaintRect]>>,
    /// The resolved mask layers, LOCAL to the LocalBorderBox transform
    /// (resolved at the exact local paint offset; snapped in local space).
    pub mask_layers: Option<Arc<[DisplayMaskLayer]>>,
    /// The unenclosed source rect of the MaskClip slot, LOCAL to the
    /// LocalBorderBox transform (PaintTreeNode::ResolvedMaskClipRect); the
    /// MaskClip node holds its enclosing rect.
    pub mask_clip_rect: Option<PaintRect>,
}

/// Property nodes compare by identity (they are live objects).
impl PartialEq for RechromPaintRareData {
    fn eq(&self, other: &Self) -> bool {
        (match (&self.fixed_background_transform, &other.fixed_background_transform) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }) && self.non_layer_cull_rects == other.non_layer_cull_rects
            && self.outline_rects == other.outline_rects
            && self.mask_layers == other.mask_layers
            && self.mask_clip_rect == other.mask_clip_rect
    }
}

impl RechromPaintData {
    pub fn Rare(&self) -> Option<&RechromPaintRareData> {
        self.rare.as_deref()
    }

    /// Replaces the rare values; no allocation while all of them are empty.
    pub fn SetRare(&mut self, rare: RechromPaintRareData) {
        if rare == RechromPaintRareData::default() {
            self.rare = None;
        } else if self.rare.as_deref() != Some(&rare) {
            self.rare = Some(Box::new(rare));
        }
    }

    /// The non-layer cull rects (CullRectUpdater's update of a visit that
    /// needs no property update), leaving every other value as it is.
    pub fn SetNonLayerCullRects(&mut self, rects: Option<(Option<PaintRect>, Option<PaintRect>)>) {
        match &mut self.rare {
            Some(rare) => {
                rare.non_layer_cull_rects = rects;
                if **rare == RechromPaintRareData::default() {
                    self.rare = None;
                }
            }
            None if rects.is_some() => {
                self.rare = Some(Box::new(RechromPaintRareData {
                    non_layer_cull_rects: rects,
                    ..Default::default()
                }));
            }
            None => {}
        }
    }

    /// The inline-continuation outline values (PrePaint's outline grouping
    /// pass), leaving every other value as it is.
    pub fn SetOutline(&mut self, paints_outline: bool, outline_rects: Option<Arc<[PaintRect]>>) {
        self.paints_outline = paints_outline;
        match &mut self.rare {
            Some(rare) => {
                rare.outline_rects = outline_rects;
                if **rare == RechromPaintRareData::default() {
                    self.rare = None;
                }
            }
            None if outline_rects.is_some() => {
                self.rare = Some(Box::new(RechromPaintRareData {
                    outline_rects,
                    ..Default::default()
                }));
            }
            None => {}
        }
    }
}

impl std::fmt::Debug for RechromPaintData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RechromPaintData")
            .field("paints_outline", &self.paints_outline)
            .field(
                "fixed_background_acts_as_scroll",
                &self.fixed_background_acts_as_scroll,
            )
            .finish_non_exhaustive()
    }
}

impl PrePaintFragmentData {
    pub fn new() -> Self {
        Self::default()
    }

    fn EnsureRareData(&mut self) -> &mut RareData {
        self.rare_data.get_or_insert_with(Default::default)
    }

    /// Source: fragment_data.h:32-38. Physical offset of this fragment's
    /// local border box top-left from the origin of the transform node of
    /// its property tree state (LOCAL space, not the flat document offset).
    pub fn PaintOffset(&self) -> PhysicalOffset {
        self.paint_offset
    }

    pub fn SetPaintOffset(&mut self, paint_offset: PhysicalOffset) {
        self.paint_offset = paint_offset;
    }

    /// Not Chromium: the record of this occurrence's last PrePaint visit.
    pub fn WalkRecord(&self) -> &PrePaintWalkRecord {
        &self.walk_record
    }

    pub fn SetWalkRecord(&mut self, record: PrePaintWalkRecord) {
        self.walk_record = record;
    }

    /// Whether a PrePaint walk produced this occurrence's state.
    pub fn WasWalked(&self) -> bool {
        self.walk_record.last_walk != 0
    }

    /// LayoutBox::PreviousGapGeometries (see `previous_gap_rules`).
    pub fn PreviousGapRules(&self) -> Option<&Arc<layout::result::GapRulePaintData>> {
        self.previous_gap_rules.as_ref()
    }

    pub fn SetPreviousGapRules(&mut self, rules: Option<Arc<layout::result::GapRulePaintData>>) {
        self.previous_gap_rules = rules;
    }

    /// See `mask_suppresses_opacity`.
    pub fn MaskSuppressesOpacity(&self) -> bool {
        self.mask_suppresses_opacity
    }

    /// Written by the property update that resolved the mask layers.
    pub fn SetMaskSuppressesOpacity(&mut self, suppresses: bool) {
        self.mask_suppresses_opacity = suppresses;
    }

    /// Not Chromium: see `carried_clients`.
    pub fn CarriedClientsMut(&mut self) -> &mut CarriedClients {
        &mut self.carried_clients
    }

    /// Not Chromium: the Rechrom-only paint values of this occurrence (see
    /// `RechromPaintData`).
    pub fn RechromPaint(&self) -> &RechromPaintData {
        &self.rechrom_paint
    }

    pub fn RechromPaintMut(&mut self) -> &mut RechromPaintData {
        &mut self.rechrom_paint
    }

    /// Source: fragment_data.h:104-110.
    pub fn PaintProperties(&self) -> Option<&ObjectPaintProperties> {
        self.rare_data.as_ref()?.paint_properties.as_deref()
    }

    pub fn PaintPropertiesMut(&mut self) -> Option<&mut ObjectPaintProperties> {
        self.rare_data.as_mut()?.paint_properties.as_deref_mut()
    }

    /// Source: fragment_data.h:111-118.
    pub fn EnsurePaintProperties(&mut self) -> &mut ObjectPaintProperties {
        self.EnsureRareData()
            .paint_properties
            .get_or_insert_with(Default::default)
    }

    /// Source: fragment_data.h:119-122. Dropping the ObjectPaintProperties
    /// releases every slot node (artifacts still naming one keep it alive).
    pub fn ClearPaintProperties(&mut self) {
        if let Some(rare_data) = &mut self.rare_data {
            rare_data.paint_properties = None;
        }
    }

    /// Whether this occurrence owns any paint property node (replaces
    /// the PrePaint node's former own-key check).
    pub fn HasPaintProperties(&self) -> bool {
        self.PaintProperties()
            .is_some_and(ObjectPaintProperties::HasAnyNode)
    }

    /// Whether the slot of `role` holds a node of this occurrence (replaces
    /// `PaintTreeNode::HasOwnPropertyRole`).
    pub fn HasPropertyRole(&self, role: PaintPropertyRole) -> bool {
        self.PaintProperties()
            .is_some_and(|properties| properties.HasRole(role))
    }

    pub fn HasPropertySlot(&self, slot: ObjectPaintPropertySlot) -> bool {
        self.PaintProperties()
            .is_some_and(|properties| properties.HasSlot(slot))
    }

    /// Source: fragment_data.h:137-142 and fragment_data.cc:145-162: the
    /// cached local border box state, or the root state when it was never
    /// set (Chromium's NOTREACHED / DumpWithoutCrashing fallback).
    pub fn LocalBorderBoxProperties(&self) -> PropertyTreeState {
        match self.LocalBorderBoxPropertiesRef() {
            Some(state) => state.clone(),
            None => self.LocalBorderBoxPropertiesFallback(),
        }
    }

    /// The cached local border box state without the fallback, borrowed.
    pub fn LocalBorderBoxPropertiesRef(&self) -> Option<&PropertyTreeState> {
        self.rare_data
            .as_ref()?
            .local_border_box_properties
            .as_ref()
    }

    #[cold]
    #[inline(never)]
    fn LocalBorderBoxPropertiesFallback(&self) -> PropertyTreeState {
        debug_assert!(false, "LocalBorderBoxProperties read before it was set");
        PropertyTreeState::default()
    }

    /// One node of `LocalBorderBoxProperties()`, without cloning the others.
    fn LocalBorderBoxNode<T>(&self, pick: impl Fn(&PropertyTreeState) -> &Arc<T>) -> Arc<T> {
        match self.LocalBorderBoxPropertiesRef() {
            Some(state) => pick(state).clone(),
            None => pick(&self.LocalBorderBoxPropertiesFallback()).clone(),
        }
    }

    /// Source: fragment_data.h:143-146.
    pub fn HasLocalBorderBoxProperties(&self) -> bool {
        self.LocalBorderBoxPropertiesRef().is_some()
    }

    /// Source: fragment_data.h:147-151.
    pub fn ClearLocalBorderBoxProperties(&mut self) {
        if let Some(rare_data) = &mut self.rare_data {
            rare_data.local_border_box_properties = None;
        }
    }

    /// Source: fragment_data.h:152-155.
    pub fn SetLocalBorderBoxProperties(&mut self, state: PropertyTreeState) {
        self.EnsureRareData().local_border_box_properties = Some(state);
    }

    /// Source: fragment_data.h:157-162.
    pub fn SetCullRect(&mut self, cull_rect: CullRect) {
        self.EnsureRareData().cull_rect = cull_rect;
    }

    pub fn GetCullRect(&self) -> CullRect {
        self.rare_data
            .as_ref()
            .map_or_else(DefaultCullRect, |rare_data| rare_data.cull_rect)
    }

    /// Source: fragment_data.h:163-168.
    pub fn SetContentsCullRect(&mut self, contents_cull_rect: CullRect) {
        self.EnsureRareData().contents_cull_rect = contents_cull_rect;
    }

    pub fn GetContentsCullRect(&self) -> CullRect {
        self.rare_data
            .as_ref()
            .map_or_else(DefaultCullRect, |rare_data| rare_data.contents_cull_rect)
    }

    /// Source: fragment_data.h:170-177 `ContentsProperties`: the state that
    /// paints this fragment's contents (overflow clip, scroll translation).
    pub fn ContentsProperties(&self) -> PropertyTreeState {
        PropertyTreeState {
            transform: self.ContentsTransform(),
            clip: self.ContentsClip(),
            effect: self.ContentsEffect(),
        }
    }

    /// Source: fragment_data.cc:55-65 `PreTransform`: the parent of the
    /// outermost CSS transform node, else the local border box transform.
    pub fn PreTransform(&self, access: &PropertyAccess) -> Arc<TransformPaintPropertyNode> {
        if let Some(properties) = self.PaintProperties() {
            if let Some(transform) = properties.CSSTransformPropertiesOutsideToInside().next() {
                let parent = transform.Parent(access);
                debug_assert!(parent.is_some());
                if let Some(parent) = parent {
                    return parent.clone();
                }
            }
        }
        self.LocalBorderBoxNode(|state| &state.transform)
    }

    /// Source: fragment_data.cc:67-87 `ContentsTransform`. Chromium first
    /// returns the TransformIsolationNode alias; paint_model has no parent
    /// alias node kind and Rechrom builds no isolation nodes, so that step
    /// is absent until both exist.
    pub fn ContentsTransform(&self) -> Arc<TransformPaintPropertyNode> {
        if let Some(properties) = self.PaintProperties() {
            if let Some(node) = properties
                .ScrollTranslation()
                .or_else(|| properties.ReplacedContentTransform())
                .or_else(|| properties.Perspective())
                .or_else(|| properties.ContentTranslation())
            {
                return node.clone();
            }
        }
        self.LocalBorderBoxNode(|state| &state.transform)
    }

    /// The earlier Chromium name of `ContentsTransform` (the transform
    /// after the scroll translation), kept for callers translated from it.
    pub fn PostScrollTranslation(&self) -> Arc<TransformPaintPropertyNode> {
        self.ContentsTransform()
    }

    /// Source: fragment_data.cc:89-109 `PreClip`.
    pub fn PreClip(&self, access: &PropertyAccess) -> Arc<ClipPaintPropertyNode> {
        if let Some(properties) = self.PaintProperties() {
            if let Some(clip) = properties
                .ClipPathClip()
                .or_else(|| properties.MaskClip())
                .or_else(|| properties.CssClip())
                .or_else(|| properties.PixelMovingFilterClipExpander())
            {
                let parent = clip.Parent(access);
                debug_assert!(parent.is_some());
                if let Some(parent) = parent {
                    return parent.clone();
                }
            }
        }
        self.LocalBorderBoxNode(|state| &state.clip)
    }

    /// Source: fragment_data.cc:111-121 `ContentsClip` (without the
    /// ClipIsolationNode alias step, see `ContentsTransform`).
    pub fn ContentsClip(&self) -> Arc<ClipPaintPropertyNode> {
        if let Some(properties) = self.PaintProperties() {
            if let Some(node) = properties
                .OverflowClip()
                .or_else(|| properties.InnerBorderRadiusClip())
            {
                return node.clone();
            }
        }
        self.LocalBorderBoxNode(|state| &state.clip)
    }

    /// Source: fragment_data.cc:123-135 `PreEffect`.
    pub fn PreEffect(&self, access: &PropertyAccess) -> Arc<EffectPaintPropertyNode> {
        if let Some(properties) = self.PaintProperties() {
            if let Some(effect) = properties.Effect().or_else(|| properties.Filter()) {
                let parent = effect.Parent(access);
                debug_assert!(parent.is_some());
                if let Some(parent) = parent {
                    return parent.clone();
                }
            }
        }
        self.LocalBorderBoxNode(|state| &state.effect)
    }

    /// Source: fragment_data.cc:137-143 `ContentsEffect` (without the
    /// EffectIsolationNode alias step, see `ContentsTransform`).
    pub fn ContentsEffect(&self) -> Arc<EffectPaintPropertyNode> {
        self.LocalBorderBoxNode(|state| &state.effect)
    }
}
