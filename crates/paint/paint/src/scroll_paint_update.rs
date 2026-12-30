//! Retained paint coverage and scroll-only paint-property updates.
//!
//! Like CullRectUpdater/UseCachedSubsequence, the old painted region stays in
//! contents coordinates. Updating a scroll translation never moves that region.
#![allow(non_snake_case)]

use paint_artifact::{
    display_item_id::DisplayItemIdType,
    geometry_mapper::{MapRectToRoot, MapRectWithTransforms, MultiplyTransforms},
    paint_property_tree::{
        ClipPaintPropertyNode, EffectPaintPropertyNode, PaintPropertyNodeStore, PaintPropertyOwner,
        PropertyTreeState, TransformPaintPropertyNode,
    },
    PaintRect,
};
use paint_artifact::{artifact_access, DisplayItem, PaintPhase, PaintRecording};
use paint_painter_base::{paint_context, paint_info, paint_object, PainterRegistry};
use prepaint::fragment_data::PrePaintFragmentData;
use prepaint::pre_paint_tree_walk::{
    PaintFragmentSource, PrePaintTreeWalk,
};

use crate::PaintArtifact;
use layout::result::{FragmentPaintData, PaintFragmentCursor, StickyPositionPaintData};
use paint_input_types::layout_input::{Offset, Size, TransformMatrix};
use layout_style::style::computed_style_constants::EFillAttachment;
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone)]
struct FragmentCoverage {
    offset: Offset,
    size: Size,
    sticky_offset: Offset,
    /// LocalBorderBoxProperties: the space of this occurrence's records and
    /// of `unrecorded_visual_rect`, mapped to root by the current world
    /// transform of its live nodes.
    properties: PropertyTreeState,
    /// Ink which existed in Layout but was outside Paint's recorded cull at
    /// capture time. If scrolling exposes it, the retained artifact cannot
    /// provide pixels and Paint must record the newly visible content.
    unrecorded_visual_rect: Option<PaintRect>,
    controls: Option<OverflowControlGeometry>,
}

/// The phase an overflow-control owner re-records its controls in during a
/// retained scroll. Their records live in the owner's LocalBorderBoxProperties
/// space like every other drawing, so the coverage's `properties` map them;
/// no separate geometry is retained.
#[derive(Clone)]
struct OverflowControlGeometry {
    phase: PaintPhase,
}

#[derive(Clone)]
struct MaskOutput {
    effect_id: u64,
    transform: Arc<TransformPaintPropertyNode>,
    recorded_rect: PaintRect,
    recorded_world: TransformMatrix,
}

#[derive(Clone)]
pub struct RetainedScrollPaintState {
    fragments: Vec<FragmentCoverage>,
    // Recorded identity, never traversal order or a borrowed fragment address.
    // Logical out-of-flow reparenting can differ from source fragment order.
    fragment_indices: HashMap<(u64, u64, u64, u32), usize>,
    // Physical preorder ranges let a certified unchanged subtree satisfy the
    // retained identity proof without walking every descendant. Paint's
    // logical tree may reparent OOF descendants, so these are deliberately
    // separate from `fragment_indices`.
    physical_ranges: HashMap<(u64, u64, u64, u32), (usize, usize)>,
    masks: Vec<MaskOutput>,
    coverage_groups: Vec<CoverageGroup>,
    /// Whether Paint folded a live scroll offset into background drawing
    /// commands. Property-driven backgrounds keep their existing records.
    has_scroll_dependent_background: bool,
    /// PaintArtifact::recording_revision this state describes: the full
    /// Paint it was captured after, advanced by this path's own updates.
    /// The capture derives its coverage from that recording (which clients
    /// drew, and the retained PrePaint nodes Paint recorded them from), so a
    /// later full Paint (a new recording) requires a fresh capture. This is
    /// independent of the dirty-bit proof, which PrePaintTreeWalk guards
    /// separately (PrePaintConsumedSinceRecording).
    recording_revision: u64,
}

fn fragment_identity(f: &FragmentPaintData) -> (u64, u64, u64, u32) {
    (
        f.ViewNodeId(),
        f.ViewFragmentInstanceId(),
        f.paint.DisplayItemClientId(),
        f.ViewDisplayItemFragment(),
    )
}

/// Physical preorder ranges over Layout's own fragment tree, the traversal
/// `collect_current_fragments` validates against: the children PrePaint
/// visits (pre_paint_tree_walk.cc:1543-1582 WalkChildren), with
/// LayoutSVGHiddenContainer subtrees excluded as PrePaint creates no owners
/// beneath them. No retained PrePaint child storage is read.
fn collect_source_physical_ranges(
    source: PaintFragmentSource<'_>,
    ranges: &mut HashMap<(u64, u64, u64, u32), (usize, usize)>,
    next: &mut usize,
) -> bool {
    let f = source.PaintData();
    let key = fragment_identity(f);
    let start = *next;
    *next += 1;
    let hidden = f.paint.IsSVGHiddenContainer();
    for child in source.Children() {
        if hidden || child.paint.IsSVGHiddenContainer() {
            continue;
        }
        if !collect_source_physical_ranges(child, ranges, next) {
            return false;
        }
    }
    ranges.insert(key, (start, *next)).is_none()
}

/// One occurrence the last PrePaint walk produced FragmentData for, with
/// the values the retained coverage records.
struct CapturedOccurrence<'a> {
    cursor: PaintFragmentCursor<'a>,
    data: &'a PrePaintFragmentData,
    /// The paint offset the recorded ops use: FragmentData::PaintOffset, in
    /// the LocalBorderBoxProperties transform space (fragment_data.h:32-38).
    paint_offset: Offset,
    /// The cull rect Paint tested this occurrence's drawings against when it
    /// recorded them: a PaintLayer object's FragmentData cull rect
    /// (CullRectUpdater::SetFragmentCullRect, cull_rect_updater.cc:51-90;
    /// read by BoxFragmentPainter), else the PaintInfo cull the walk carried
    /// (its own rects, or its paint parent's contents cull rect).
    self_cull_rect: Option<PaintRect>,
    applies_mask: bool,
}

/// The walked occurrences below `cursor` in fragment tree order (an
/// embedded frame's LayoutView after its owner's children), each with the
/// cull rect it painted with; `parent_contents_cull` is the paint parent's.
fn gather<'a>(
    prepaint: &'a PrePaintTreeWalk,
    cursor: PaintFragmentCursor<'a>,
    parent_contents_cull: Option<PaintRect>,
    nodes: &mut Vec<CapturedOccurrence<'a>>,
) {
    let Some(data) = cursor
        .PrePaintData::<PrePaintFragmentData>()
        .filter(|data| data.WasWalked())
    else {
        return;
    };
    let record = data.WalkRecord();
    // Both pairs are in local property space: a layer object's FragmentData
    // cull rects in its LocalBorderBox / Contents transform space
    // (cull_rect_updater.cc:51-90), a non-layer object's PaintInfo cull rects
    // in its LocalBorderBox transform space, as PrePaint writes them.
    let (self_cull_rect, contents_cull_rect) = if record.layer_cull_rects {
        (data.GetCullRect().Rect(), data.GetContentsCullRect().Rect())
    } else {
        data.RechromPaint()
            .Rare()
            .and_then(|rare| rare.non_layer_cull_rects)
            .unwrap_or((parent_contents_cull, parent_contents_cull))
    };
    let local = data.PaintOffset();
    let object = paint_object::PaintObject::FromCursor(cursor, Default::default());
    nodes.push(CapturedOccurrence {
        cursor,
        data,
        paint_offset: Offset {
            x: local.left.ToDouble(),
            y: local.top.ToDouble(),
        },
        self_cull_rect,
        applies_mask: object.applies_mask(),
    });
    for child in cursor.Children() {
        gather(prepaint, child, contents_cull_rect, nodes);
    }
    if let Some(view) = prepaint.LocalFrameView(cursor.PaintData().paint.DisplayItemClientId()) {
        gather(prepaint, view.Root(), contents_cull_rect, nodes);
    }
}

#[derive(Clone)]
struct CoverageGroup {
    properties: PropertyTreeState,
    recorded_world: TransformMatrix,
    // Fast group proofs. If either enclosure contains the corresponding
    // mapped output, every member passes the exact per-fragment predicate.
    recorded_visible_intersection: Option<PaintRect>,
    recorded_cull_intersection: PaintRect,
    members: Vec<(PaintRect, Option<PaintRect>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPaintInvalidation {
    MissingCoverage,
    FragmentChanged,
    CoverageExceeded,
    PropertyChanged,
    UnsupportedTransform,
    ScrollbarChanged,
    CaretNeedsPaint,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollPropertyUpdate {
    pub updated_chunks: usize,
    pub updated_scrollbar_records: usize,
}

fn world_transform(
    node: &Arc<TransformPaintPropertyNode>,
    worlds: &mut BTreeMap<u64, TransformMatrix>,
) -> TransformMatrix {
    if let Some(matrix) = worlds.get(&node.id) {
        return *matrix;
    }
    let (parent_link, local) = paint_artifact::property_cell::with_access(|access| {
        let state = node.state(access);
        (state.parent.clone(), state.matrix)
    });
    let parent = parent_link
        .as_ref()
        .map_or_else(TransformMatrix::default, |parent| {
            world_transform(parent, worlds)
        });
    let matrix = MultiplyTransforms(&parent, &local);
    worlds.insert(node.id, matrix);
    matrix
}

fn property_world(
    state: &PropertyTreeState,
    worlds: &mut BTreeMap<u64, TransformMatrix>,
) -> Option<TransformMatrix> {
    let matrix = world_transform(&state.transform, worlds);
    let m = &matrix.values;
    (m.iter().all(|v| v.is_finite())
        && [2, 3, 6, 7, 8, 9, 11, 14].iter().all(|&i| m[i] == 0.0)
        && m[10] == 1.0
        && m[15] == 1.0
        && m[0] * m[5] - m[1] * m[4] != 0.0)
        .then_some(matrix)
}

/// Keep the recorded region fixed, as CullRectUpdater does for a retained
/// scroll translation. Prove the complete affine linear map is unchanged;
/// then root-space regions differ by translation only. No inverse AABB of a
/// rotated rectangle is used as a claim of recorded source coverage.
fn rebase_rect(
    rect: PaintRect,
    from: &TransformMatrix,
    to: &TransformMatrix,
) -> Option<(PaintRect, Offset)> {
    let a = &from.values;
    let b = &to.values;
    if !a.iter().chain(b).all(|value| value.is_finite())
        || (0..16).any(|i| i != 12 && i != 13 && a[i] != b[i])
    {
        return None;
    }
    let dx = b[12] - a[12];
    let dy = b[13] - a[13];
    let result = PaintRect {
        x: rect.x + dx,
        y: rect.y + dy,
        ..rect
    };
    let roundoff = Offset {
        x: 16.0
            * f64::EPSILON
            * (rect.x.abs() + a[12].abs() + b[12].abs() + result.x.abs() + rect.width.abs()),
        y: 16.0
            * f64::EPSILON
            * (rect.y.abs() + a[13].abs() + b[13].abs() + result.y.abs() + rect.height.abs()),
    };
    [
        result.x,
        result.y,
        result.width,
        result.height,
        roundoff.x,
        roundoff.y,
    ]
    .iter()
    .all(|value| value.is_finite())
    .then_some((result, roundoff))
}

fn intersection(a: PaintRect, b: PaintRect) -> PaintRect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    PaintRect {
        x,
        y,
        width: (a.x + a.width).min(b.x + b.width).max(x) - x,
        height: (a.y + a.height).min(b.y + b.height).max(y) - y,
    }
}

fn mask_outputs(
    nodes: &[CapturedOccurrence<'_>],
    worlds: &mut BTreeMap<u64, TransformMatrix>,
) -> Option<BTreeMap<u64, PaintRect>> {
    let mut outputs = BTreeMap::new();
    for node in nodes {
        if !node.applies_mask {
            continue;
        }
        let mask_layers = node
            .data
            .RechromPaint()
            .Rare()
            .and_then(|rare| rare.mask_layers.as_deref())
            .unwrap_or(&[]);
        let mut masks = mask_layers.iter();
        let mut rect = masks.next()?.clip_rect;
        for mask in masks {
            // Same rectangle union as PrePaint's mask cull, including empty
            // layers. This is an output enclosure, never an opaque-fill claim.
            let x = rect.x.min(mask.clip_rect.x);
            let y = rect.y.min(mask.clip_rect.y);
            rect = PaintRect {
                x,
                y,
                width: (rect.x + rect.width).max(mask.clip_rect.x + mask.clip_rect.width) - x,
                height: (rect.y + rect.height).max(mask.clip_rect.y + mask.clip_rect.height) - y,
            };
        }
        // The object's own Mask effect: its ObjectPaintProperties Mask slot
        // (object_paint_properties.h:370-381), whose parent is the masked
        // content's effect.
        let mask_effect = node.data.PaintProperties()?.Mask().cloned()?;
        let content_effect_id = paint_artifact::property_cell::with_access(|access| {
            mask_effect.Parent(access).map(|parent| parent.id)
        })?;
        // The mask layers' clip rects are in the object's LocalBorderBox
        // transform space (the MaskClip node's local transform space,
        // paint_property_tree_builder.cc UpdateMaskClip); the root output is
        // that node's world transform, live ScrollTranslations included.
        let local_transform = node.data.LocalBorderBoxProperties().transform;
        let world = world_transform(&local_transform, worlds);
        outputs.insert(content_effect_id, MapRectToRoot(rect, &[world])?);
    }
    Some(outputs)
}

fn effect_mask_output(
    effect: &Arc<EffectPaintPropertyNode>,
    own: &BTreeMap<u64, PaintRect>,
    cache: &mut BTreeMap<u64, Option<PaintRect>>,
) -> Option<Option<PaintRect>> {
    if let Some(bounds) = cache.get(&effect.id) {
        return Some(*bounds);
    }
    let (parent, has_mask) = paint_artifact::property_cell::with_access(|access| {
        let state = effect.state(access);
        (state.parent.clone(), state.has_mask)
    });
    let mut bounds = match &parent {
        Some(parent) => effect_mask_output(parent, own, cache)?,
        None => None,
    };
    if let Some(&mask) = own.get(&effect.id) {
        bounds = Some(bounds.map_or(mask, |parent| intersection(parent, mask)));
    } else if has_mask {
        // Legacy standalone wrapper without a formal source is not reusable.
        return None;
    }
    cache.insert(effect.id, bounds);
    Some(bounds)
}

#[derive(Clone, Copy, Default)]
struct ClipOutput {
    visible: Option<PaintRect>,
    hard: Option<PaintRect>,
}

fn clip_output(
    clip: &Arc<ClipPaintPropertyNode>,
    viewport: Option<&Arc<ClipPaintPropertyNode>>,
    worlds: &mut BTreeMap<u64, TransformMatrix>,
    cache: &mut BTreeMap<u64, ClipOutput>,
) -> Option<ClipOutput> {
    if let Some(bounds) = cache.get(&clip.id) {
        return Some(*bounds);
    }
    let (has_filter, parent, rect, transform, has_path) =
        paint_artifact::property_cell::with_access(|access| {
            let state = clip.state(access);
            (
                state.pixel_moving_filter.is_some(),
                state.parent.clone(),
                state.rect,
                state.local_transform_space.clone(),
                state.clip_path.is_some(),
            )
        });
    if has_filter {
        return None;
    }
    let mut output = match &parent {
        Some(parent) => clip_output(parent, viewport, worlds, cache)?,
        None => ClipOutput::default(),
    };
    if let Some(rect) = rect {
        let world = world_transform(&transform, worlds);
        let rect = MapRectToRoot(rect, &[world])?;
        output.visible = Some(
            output
                .visible
                .map_or(rect, |parent| intersection(parent, rect)),
        );
        // Identify the actual viewport-owned property entity, never a guessed
        // numeric ID or a rectangle which merely happens to match the viewport.
        if !viewport.is_some_and(|viewport| clip.lifecycle.same_node(&viewport.lifecycle)) {
            output.hard = Some(
                output
                    .hard
                    .map_or(rect, |parent| intersection(parent, rect)),
            );
        }
    } else if has_path {
        return None;
    }
    cache.insert(clip.id, output);
    Some(output)
}

fn visible_output(
    state: &PropertyTreeState,
    masks: &BTreeMap<u64, PaintRect>,
    mask_cache: &mut BTreeMap<u64, Option<PaintRect>>,
    viewport: Option<&Arc<ClipPaintPropertyNode>>,
    worlds: &mut BTreeMap<u64, TransformMatrix>,
    clip_cache: &mut BTreeMap<u64, ClipOutput>,
    fringe: f64,
) -> Option<Option<PaintRect>> {
    // BorderBoxProperties excludes this owner's overflow clip, unlike
    // node.clip (the geometry used for its children). Its background, border
    // and shadow need the real border-box chain's complete visible region.
    let clips = clip_output(&state.clip, viewport, worlds, clip_cache)?;
    let mut visible = clips.visible;
    if let Some(rect) = &mut visible {
        if !rect.is_empty() {
            rect.x -= fringe;
            rect.y -= fringe;
            rect.width += 2.0 * fringe;
            rect.height += 2.0 * fringe;
        }
    }
    // Expand viewport sampling before applying every real non-viewport hard
    // output enclosure. Clip/mask exterior is known transparent; it does not
    // require newly recorded source pixels. Rounded/path bounding rectangles
    // are conservative enclosures, never claims that their corners are filled.
    if let Some(hard) = clips.hard {
        visible = Some(visible.map_or(hard, |clip| intersection(clip, hard)));
    }
    if let Some(mask) = effect_mask_output(&state.effect, masks, mask_cache)? {
        visible = Some(visible.map_or(mask, |clip| intersection(clip, mask)));
    }
    Some(visible)
}

impl RetainedScrollPaintState {
    pub(crate) fn capture(
        prepaint: &PrePaintTreeWalk,
        source: PaintFragmentSource<'_>,
        store: &PaintPropertyNodeStore,
        artifact: &PaintArtifact,
    ) -> Option<Self> {
        let mut nodes = Vec::new();
        gather(prepaint, source.Cursor(), None, &mut nodes);
        let mut fragments = Vec::with_capacity(nodes.len());
        let mut fragment_indices = HashMap::with_capacity(nodes.len());
        let mut worlds = BTreeMap::new();
        let masks = mask_outputs(&nodes, &mut worlds)?;
        let mut mask_cache = BTreeMap::new();
        let mut clip_cache = BTreeMap::new();
        let mut retained_masks = Vec::new();
        let mut coverage_groups = Vec::<CoverageGroup>::new();
        let mut coverage_group_indices: HashMap<((usize, usize, usize), [u64; 16]), usize> =
            HashMap::new();
        let recorded_clients: HashSet<(u64, u32)> = artifact
            .display_items
            .get(&artifact_access())
            .iter()
            .filter(|item| !item.is_tombstone && item.draws_content)
            .map(|item| (item.id.client_id, item.id.fragment))
            .collect();
        let has_scroll_dependent_background = nodes
            .iter()
            .any(|node| {
                has_scroll_dependent_background(
                    node.cursor.PaintData(),
                    node.data.RechromPaint().fixed_background_acts_as_scroll,
                )
            });
        for node in &nodes {
            if !node.applies_mask {
                continue;
            }
            let data = node.data;
            let mask_effect = data.PaintProperties()?.Mask().cloned()?;
            let effect_id = paint_artifact::property_cell::with_access(|access| {
                mask_effect.Parent(access).map(|parent| parent.id)
            })?;
            let state = data.LocalBorderBoxProperties();
            let world = property_world(&state, &mut worlds)?;
            retained_masks.push(MaskOutput {
                effect_id,
                transform: state.transform.clone(),
                recorded_rect: *masks.get(&effect_id)?,
                recorded_world: world,
            });
        }
        for node in nodes {
            let f = node.cursor.PaintData();
            let data = node.data;
            // Only objects PrePaint actually reached can be retained: their
            // FragmentData carries the LocalBorderBoxProperties the builder
            // set (fragment_data.h:137-146). This is a presence gate; no
            // revision is compared (see collect_current_fragments).
            if !data.HasLocalBorderBoxProperties() {
                return None;
            }
            let properties = data.LocalBorderBoxProperties();
            let paint_offset = node.paint_offset;
            let self_cull_rect = node.self_cull_rect;
            // Pixel-moving effects are retained property-tree effects. Their
            // unsupported coverage mapping is isolated below to that state;
            // it must not disable retained scrolling for unrelated layers.
            // A singular transform has no drawable area. Keep its retained
            // fragment/property identity, but omit it from the coverage proof.
            // One scale(0) menu or animation must not disable retained scroll
            // painting for the whole document.
            let world = property_world(&properties, &mut worlds);
            let recorded_visible = world.and_then(|_| {
                visible_output(
                    &properties,
                    &masks,
                    &mut mask_cache,
                    store.viewport_clip(),
                    &mut worlds,
                    &mut clip_cache,
                    0.0,
                )
            });
            let identity = fragment_identity(f);
            if fragment_indices.insert(identity, fragments.len()).is_some() {
                return None;
            }
            let paintable = f.paint.HasSource()
                && node.cursor.Style().Visibility() == style_values::EVisibility::kVisible
                && !f.ViewHidden();
            let was_recorded = recorded_clients.contains(&(
                f.paint.DisplayItemClientId(),
                f.ViewDisplayItemFragment(),
            ));
            let unrecorded_visual_rect = (paintable && !was_recorded)
                .then(|| {
                    // InkOverflowRect() / SelfInkOverflowRect() of the
                    // resident fragment or item, read live.
                    node.cursor
                        .InkOverflowRect()
                        .or(node.cursor.SelfInkOverflowRect())
                        .map(FragmentInkRect)
                        .or(f.ViewBoxSelfVisualOverflow())
                        .or_else(|| f.ViewTextGlyphInk())
                })
                .flatten()
                .map(|rect| PaintRect {
                    x: paint_offset.x + rect.offset.x,
                    y: paint_offset.y + rect.offset.y,
                    width: rect.size.width,
                    height: rect.size.height,
                })
                .filter(|rect| !rect.is_empty())
                // A visible source may legitimately emit no drawing item
                // (for example a transparent LayoutView). Paint culls a box
                // only when its local visual rect misses self_cull_rect, so
                // retain the same predicate here. Treating every non-recorded
                // client as culled rejects every property-only scroll update.
                // Source: box_fragment_painter.cc IsVisible;
                //         paint_layer_painter.cc ShouldUseCachedSubsequence.
                .filter(|rect| {
                    self_cull_rect
                        .is_some_and(|cull| intersection(*rect, cull).is_empty())
                });
            if let (Some(world), Some(recorded_visible)) = (world, recorded_visible) {
                if paintable && was_recorded {
                    if let Some(local_recorded_cull) = self_cull_rect {
                        // FragmentData retains the cull in local property
                        // space. Coverage validation compares it with root
                        // visible output across frames, so normalize exactly
                        // once at this retained-artifact boundary.
                        let recorded_cull = MapRectWithTransforms(
                            local_recorded_cull,
                            std::slice::from_ref(&world),
                            false,
                        )?;
                        let key = (
                            state_cache_key(&properties),
                            world.values.map(f64::to_bits),
                        );
                        if let Some(&index) = coverage_group_indices.get(&key) {
                            let group = &mut coverage_groups[index];
                            group.recorded_cull_intersection =
                                intersection(group.recorded_cull_intersection, recorded_cull);
                            group.recorded_visible_intersection =
                                match (group.recorded_visible_intersection, recorded_visible) {
                                    (Some(a), Some(b)) => Some(intersection(a, b)),
                                    _ => None,
                                };
                            group.members.push((recorded_cull, recorded_visible));
                        } else {
                            coverage_group_indices.insert(key, coverage_groups.len());
                            coverage_groups.push(CoverageGroup {
                                properties: properties.clone(),
                                recorded_world: world,
                                recorded_visible_intersection: recorded_visible,
                                recorded_cull_intersection: recorded_cull,
                                members: vec![(recorded_cull, recorded_visible)],
                            });
                        }
                    }
                }
            }
            fragments.push(FragmentCoverage {
                offset: node.cursor.ViewOffsetInContainer(),
                size: f.ViewSize(),
                sticky_offset: f.paint.StickyOffset(),
                properties: properties,
                unrecorded_visual_rect,
                // PaintLayerScrollableArea::ShouldOverflowControlsPaintAsOverlay
                // of the box's live scrollable area, when it owns controls.
                controls: f
                    .OverflowControls()
                    .map(|controls| controls.ShouldOverflowControlsPaintAsOverlay())
                    .map(|should_paint_as_overlay| {
                        let object = paint_object::PaintObject::FromCursor(
                            node.cursor,
                            Default::default(),
                        );
                        OverflowControlGeometry {
                            phase: if should_paint_as_overlay {
                                if object.is_self_painting_layer()
                                    || object.needs_reorder_overlay_overflow_controls()
                                {
                                    PaintPhase::kOverlayOverflowControls
                                } else {
                                    PaintPhase::kForeground
                                }
                            } else {
                                PaintPhase::kSelfBlockBackgroundOnly
                            },
                        }
                    }),
            });
        }
        let mut physical_ranges = HashMap::with_capacity(fragments.len());
        let mut physical_count = 0;
        let physical_unique =
            collect_source_physical_ranges(source, &mut physical_ranges, &mut physical_count);
        if !physical_unique || physical_count != fragments.len() {
            if browser_tracing::profile_input() {
                eprintln!(
                    "scroll-paint-capture rejected physical_unique={} physical_fragments={} paint_fragments={}",
                    physical_unique,
                    physical_count,
                    fragments.len()
                );
            }
            return None;
        }
        Some(Self {
            fragments,
            fragment_indices,
            physical_ranges,
            masks: retained_masks,
            coverage_groups,
            has_scroll_dependent_background,
            recording_revision: artifact.recording_revision,
        })
    }
}

// Validate current exported inputs while placing them in the recorded slots.
// Unknown, duplicate or missing identities still reject the whole update.
// ScrollPaintReuseRejected stages: 1 missing identity, 2 duplicate identity,
// 3 changed geometry/unowned sticky placement, 4 scroll-dependent background,
// 5 property owner/constraint change.
fn collect_current_fragments<'a>(
    source: PaintFragmentSource<'a>,
    retained: &RetainedScrollPaintState,
    nodes: &mut [Option<PaintFragmentSource<'a>>],
    offsets: &mut BTreeMap<PaintPropertyOwner, Offset>,
    sticky: &mut BTreeMap<PaintPropertyOwner, (Offset, StickyPositionPaintData)>,
    dirty_offsets: &mut BTreeMap<PaintPropertyOwner, Offset>,
    dirty_sticky: &mut BTreeMap<PaintPropertyOwner, (Offset, StickyPositionPaintData)>,
    explicit: &mut HashSet<usize>,
    clean_ranges: &mut Vec<(usize, usize)>,
    collected: &mut usize,
) -> bool {
    let f = source.PaintData();
    let link_offset = source.Cursor().ViewOffsetInContainer();
    let key = fragment_identity(f);
    let Some(&index) = retained.fragment_indices.get(&key) else {
        if browser_tracing::profile_input() {
            eprintln!(
                "scroll-paint-reject stage=missing-fragment node_id={} fragment_instance_id={} client_id={} fragment={}",
                f.ViewNodeId(),
                f.ViewFragmentInstanceId(),
                f.paint.DisplayItemClientId(),
                f.ViewDisplayItemFragment()
            );
        }
        browser_tracing::instant(
            "paint_reuse",
            "ScrollPaintReuseRejected",
            &[
                ("stage", 1.0),
                ("node_id", f.ViewNodeId() as f64),
                ("fragment_instance_id", f.ViewFragmentInstanceId() as f64),
                (
                    "display_item_client_id",
                    f.paint.DisplayItemClientId() as f64,
                ),
            ],
        );
        return false;
    };
    let Some(&(physical, physical_end)) = retained.physical_ranges.get(&key) else {
        return false;
    };
    if !explicit.insert(physical)
        || clean_ranges
            .iter()
            .any(|&(start, end)| physical >= start && physical < end)
    {
        if browser_tracing::profile_input() {
            eprintln!(
                "scroll-paint-reject stage=duplicate-fragment node_id={} physical={}",
                f.ViewNodeId(), physical
            );
        }
        browser_tracing::instant(
            "paint_reuse",
            "ScrollPaintReuseRejected",
            &[("stage", 2.0), ("node_id", f.ViewNodeId() as f64)],
        );
        return false;
    }
    let old = &retained.fragments[index];
    // Chromium proves "nothing changed since the last PrePaint" with the
    // LayoutObject dirty bits PrePaintTreeWalk admits nodes by
    // (core/paint/pre_paint_tree_walk.cc:418-436: NeedsPaintPropertyUpdate,
    // ShouldCheckForPaintInvalidation and their descendant variants, plus
    // the PrePaint subtree-walk reasons). Read them live from the bound
    // source LayoutObject; hand-built fixtures keep the slot snapshot.
    //
    // PrePaintTreeWalk clears those bits on every object it visits
    // (pre_paint_tree_walk.cc:1584-1585), never this retained path, which
    // runs no walk. A clean bit therefore proves "unchanged since the last
    // PrePaint"; TryUpdateScrollPropertiesWithPrePaint admits this proof
    // only while that PrePaint is the one the artifact was recorded from
    // (PrePaintConsumedSinceRecording), and the captured state is retaken
    // after every recording. Any bit set since then (including this
    // path's own scroll refresh, PaintLayerScrollableArea::
    // UpdateScrollOffset -> SetNeedsPaintPropertyUpdate, which stays set
    // until the next walk) is visible and reports a change.
    let invalidation = f
        .paint
        .LivePrePaintInvalidation()
        .unwrap_or(f.pre_paint_invalidation);
    let self_clean = !invalidation.own();
    let geometry_same = link_offset == old.offset && f.ViewSize() == old.size;
    // A whole physical subtree is unchanged when neither this object nor any
    // descendant is dirty. Its own position in the container is checked too:
    // a parent's relayout can move a cache-hit child without dirtying it.
    // Descendant positions are relative to their (clean) containers.
    if self_clean && !invalidation.descendants() && geometry_same {
        explicit.remove(&physical);
        if clean_ranges
            .iter()
            .any(|&(start, end)| start < physical_end && physical < end)
            || explicit
                .iter()
                .any(|&position| position >= physical && position < physical_end)
        {
            return false;
        }
        clean_ranges.push((physical, physical_end));
        *collected += physical_end - physical;
        return true;
    }
    // This object alone is unchanged when its own bits are clean and it sits
    // where it was recorded (the moved-without-dirtying case above).
    let self_clean = self_clean && geometry_same;
    let unowned_sticky_change = f.paint.StickyOffset() != old.sticky_offset
        && (f.paint.StickyConstraint().is_none() || f.paint.DisplayItemClientId() == 0);
    if !self_clean && (link_offset != old.offset || f.ViewSize() != old.size || unowned_sticky_change) {
        if browser_tracing::profile_input() {
            eprintln!(
                "scroll-paint-reject stage=geometry node_id={} own_dirty={} descendants_dirty={} offset_changed={} size_changed={} sticky_changed={}",
                f.ViewNodeId(),
                invalidation.own(),
                invalidation.descendants(),
                link_offset != old.offset,
                f.ViewSize() != old.size,
                f.paint.StickyOffset() != old.sticky_offset
            );
        }
        browser_tracing::instant(
            "paint_reuse",
            "ScrollPaintReuseRejected",
            &[
                ("stage", 3.0),
                ("node_id", f.ViewNodeId() as f64),
                ("offset_changed", (link_offset != old.offset) as u8 as f64),
                ("size_changed", (f.ViewSize() != old.size) as u8 as f64),
                (
                    "sticky_changed",
                    (f.paint.StickyOffset() != old.sticky_offset) as u8 as f64,
                ),
                ("old_sticky_y", old.sticky_offset.y),
                ("new_sticky_y", f.paint.StickyOffset().y),
            ],
        );
        return false;
    }
    if !self_clean {
        nodes[index] = Some(source);
    }
    *collected += 1;
    if f.paint.DisplayItemClientId() != 0 {
        let owner = PaintPropertyOwner::Fragment {
            client: f.paint.DisplayItemClientId(),
            fragment: f.ViewDisplayItemFragment(),
        };
        // ScrollTranslation and StickyTranslation are property values. Layout
        // can refresh them while the fragment's own dirty bits stay clean,
        // so read owners that already have one of those property slots even
        // when the fragment itself is otherwise clean.
        // Retained geometry cannot add or remove an ObjectPaintProperties
        // slot. Refresh only the existing StickyTranslation owner; an
        // unrelated dirty bit on the fragment must not turn an ordinary node into a
        // synthetic sticky-property candidate.
        let tracks_sticky = sticky.contains_key(&owner);
        if tracks_sticky {
            let Some(constraint) = f.paint.StickyConstraint() else {
                return false;
            };
            let current = (f.paint.StickyOffset(), constraint);
            if dirty_sticky
                .insert(owner, current)
                .is_some_and(|old| old != current)
            {
                return false;
            }
            sticky.insert(owner, current);
        }
        // As above, bind the live Layout value to the existing
        // ScrollTranslation slot. Property topology changes use normal
        // PrePaint/Paint instead of manufacturing a retained owner here.
        if offsets.contains_key(&owner) {
            let scroll_position = f
                .ViewScrollContainer()
                .map_or(f.paint.ScrollOffset(), |scroll| scroll.scroll_position);
            if dirty_offsets
                .insert(owner, scroll_position)
                .is_some_and(|old| old != scroll_position)
            {
                return false;
            }
            offsets.insert(owner, scroll_position);
        }
    }
    // LayoutSVGHiddenContainer remains in Layout snapshots for resource users,
    // but PrePaint creates no ordinary owners beneath that boundary. Traverse
    // the same owner-selected children when validating retained identities.
    let hidden = f.paint.IsSVGHiddenContainer();
    source
        .Children()
        .into_iter()
        .filter(|child| !hidden && !child.paint.IsSVGHiddenContainer())
        .all(|child| {
            collect_current_fragments(
                child,
                retained,
                nodes,
                offsets,
                sticky,
                dirty_offsets,
                dirty_sticky,
                explicit,
                clean_ranges,
                collected,
            )
        })
}

/// A live `PhysicalRect` ink overflow in the fragment paint-rect values the
/// coverage proof compares.
fn FragmentInkRect(rect: foundation::PhysicalRect) -> paint_input_types::FragmentPaintRect {
    paint_input_types::FragmentPaintRect {
        offset: foundation::LayoutOffset {
            x: rect.offset.left.ToDouble(),
            y: rect.offset.top.ToDouble(),
        },
        size: foundation::LayoutSize {
            width: rect.size.width.ToDouble(),
            height: rect.size.height.ToDouble(),
        },
    }
}

fn has_scroll_dependent_background(
    fragment: &FragmentPaintData,
    fixed_background_acts_as_scroll: bool,
) -> bool {
    if !fragment.paint.HasSource() || fragment.paint.BackgroundTransfersToView() {
        return false;
    }
    // The live `StyleRef().BackgroundLayers()` FillLayer chain; only image
    // layers depend on the scroll offset (FillLayer::GetImage).
    let Some(style) = fragment.Style() else {
        return false;
    };
    let image_layers = || {
        std::iter::successors(Some(style.BackgroundLayers()), |layer| unsafe {
            layer.Next().as_ref()
        })
        .filter(|layer| !layer.GetImage().is_null())
    };
    let single_image_layer = image_layers().nth(1).is_none();
    image_layers().any(|layer| match layer.Attachment() {
        EFillAttachment::kScroll => false,
        EFillAttachment::kLocal => fragment.ViewScrollContainer().is_some(),
        EFillAttachment::kFixed => {
            let independently_recorded = fragment.paint.CanCompositeBackgroundAttachmentFixed()
                && !fixed_background_acts_as_scroll
                && fragment.paint.BackgroundPaintLocation().PaintsBorderBox()
                && single_image_layer;
            !fixed_background_acts_as_scroll && !independently_recorded
        }
    })
}

fn contains(outer: PaintRect, inner: PaintRect, roundoff: Offset) -> bool {
    inner.is_empty()
        || (inner.x >= outer.x - roundoff.x
            && inner.y >= outer.y - roundoff.y
            && inner.x + inner.width <= outer.x + outer.width + roundoff.x
            && inner.y + inner.height <= outer.y + outer.height + roundoff.y)
}

fn state_cache_key(state: &PropertyTreeState) -> (usize, usize, usize) {
    (
        Arc::as_ptr(&state.transform) as usize,
        Arc::as_ptr(&state.clip) as usize,
        Arc::as_ptr(&state.effect) as usize,
    )
}

/// PaintPropertyTreeBuilder::UpdateScrollTranslation for scroll offsets cc
/// already applied (paint_property_tree_builder.cc:3769-3828): each
/// scroller's existing ScrollTranslation takes the offset Layout's
/// ScrollableArea holds, in place (Chromium `Node::Update`), so main-thread
/// readers (hit testing, GeometryMapper) map through it. A composited scroll
/// invalidates no paint (PaintLayerScrollableArea::
/// InvalidatePaintForScrollOffsetChange), so no coverage is proved and
/// nothing is recorded.
///
/// Check the affected sticky translations before mutating any scroll slot.
/// Blink visits the sticky descendants consumed by this scroll container
/// (paint_layer_scrollable_area.cc:2417-2440). A visit need not change a
/// property. A changed offset or constraint still needs the retained path's
/// cull and coverage checks (paint_property_tree_builder.cc:917-1037).
pub fn DirectlyUpdateCompositorScrollTranslations(
    layout: &layout::result::LayoutPaintOutput<'_>,
    scrollers: &[layout::values::PendingScrollUpdate],
    prepaint: &mut PrePaintTreeWalk,
) -> Result<ScrollPropertyUpdate, ScrollPaintInvalidation> {
    use ScrollPaintInvalidation::*;
    let store = &prepaint.property_node_store;
    let sticky = store.sticky_offsets();
    let mut offsets = store.scroll_offsets();
    let mut changed = false;
    for update in scrollers {
        let scroller = update.node_id;
        // GetScrollerObjectForNode: the document element's area is the
        // LayoutView's.
        let Some(cursor) = layout.ScrollerPaintCursor(scroller) else {
            return Err(FragmentChanged);
        };
        if !sticky.is_empty() && !cursor.AllConsumedStickyDescendants(|descendant| {
            let f = descendant.PaintData();
            let owner = PaintPropertyOwner::Fragment {
                client: f.paint.DisplayItemClientId(),
                fragment: f.ViewDisplayItemFragment(),
            };
            sticky.get(&owner).is_some_and(|(offset, constraint)| {
                f.paint.StickyOffset() == *offset
                    && f.paint.StickyConstraint().as_ref() == Some(constraint)
            })
        }) {
            return Err(PropertyChanged);
        }
        let f = cursor.PaintData();
        let owner = PaintPropertyOwner::Fragment {
            client: f.paint.DisplayItemClientId(),
            fragment: f.ViewDisplayItemFragment(),
        };
        let Some(slot) = offsets.get_mut(&owner) else {
            return Err(PropertyChanged);
        };
        // The value the retained path binds to the same slot
        // (collect_current_fragments).
        let position = f
            .ViewScrollContainer()
            .map_or(f.paint.ScrollOffset(), |scroll| scroll.scroll_position);
        changed |= *slot != position;
        *slot = position;
    }
    if !changed {
        return Ok(ScrollPropertyUpdate::default());
    }
    let updates = store
        .retained_scroll_update(&offsets, &sticky)
        .ok_or(PropertyChanged)?;
    let store = &mut prepaint.property_node_store;
    paint_artifact::property_cell::with_writer(|writer| store.ApplyRetainedScrollUpdate(writer, &updates));
    Ok(ScrollPropertyUpdate::default())
}

/// Retained records require the source unchanged-layout proof and prove
/// current coverage and real property/scrollbar semantics before publication.
/// Rejection leaves the artifact untouched and requests ordinary paint.
pub fn TryUpdateScrollPropertiesWithPrePaint(
    fragments: PaintFragmentSource<'_>,
    artifact: &mut PaintArtifact,
    prepaint: &mut PrePaintTreeWalk,
    retained_scroll_state: &mut Option<RetainedScrollPaintState>,
    retained_scroll_state_initialized: &mut bool,
    painters: &PainterRegistry,
) -> Result<ScrollPropertyUpdate, ScrollPaintInvalidation> {
    use ScrollPaintInvalidation::*;
    let started = browser_tracing::profile_input().then(std::time::Instant::now);
    if artifact.caret.is_some_and(|caret| caret.visible) {
        return Err(CaretNeedsPaint);
    }
    // PrePaintTreeWalk clears the LayoutObject paint flags it consumes
    // (pre_paint_tree_walk.cc:1584-1585). After a PrePaint-only walk (hit-test
    // preparation, a composited-animation fallback) the resident PrePaint
    // tree may describe changes this artifact never recorded while their
    // bits read clean, so the live dirty-bit proof below would accept them.
    // Only the ordinary Paint can bring the recording up to that walk.
    if prepaint.PrePaintConsumedSinceRecording() {
        if browser_tracing::profile_input() {
            eprintln!("scroll-paint-reject stage=prepaint-after-recording");
        }
        return Err(FragmentChanged);
    }
    {
        let _trace = browser_tracing::span("prepaint", "ScrollPaint.CaptureRetainedState");
        // PaintEngine keeps the state across full Paints that did not need a
        // PrePaint post-walk. The state's coverage is derived from the
        // recording it was captured after (its drawing clients and the
        // retained PrePaint nodes Paint recorded from), so a state captured
        // before the latest full Paint must be recaptured from the current
        // resident tree and artifact.
        let stale = retained_scroll_state
            .as_ref()
            .is_some_and(|state| state.recording_revision != artifact.recording_revision);
        if !*retained_scroll_state_initialized || stale {
            *retained_scroll_state = RetainedScrollPaintState::capture(
                prepaint,
                fragments,
                &prepaint.property_node_store,
                artifact,
            );
            *retained_scroll_state_initialized = true;
        }
    }
    let retained = retained_scroll_state.as_ref().ok_or(MissingCoverage)?;
    if let Some((index, chunk)) = artifact
        .chunks
        .get(&artifact_access())
        .iter()
        .enumerate()
        .find(|(_, chunk)| !chunk.CanMatchOldChunk())
    {
        if browser_tracing::profile_input() {
            eprintln!("scroll-paint-reject stage=chunk-cache index={} id={:?} cacheable={} just_created={}",
                index, chunk.id, chunk.is_cacheable, chunk.client_is_just_created);
        }
        return Err(PropertyChanged);
    }
    // This path is admitted only by Page's retained source-layout proof. No
    // property builder or temporary PrePaint state is needed for clean content.
    // Verify current geometry independently and carry Layout's resolved sticky
    // values into its existing property slot before validating recorded coverage.
    let mut nodes = vec![None; retained.fragments.len()];
    let mut offsets = prepaint.property_node_store.scroll_offsets();
    let mut sticky = prepaint.property_node_store.sticky_offsets();
    let mut dirty_offsets = BTreeMap::new();
    let mut dirty_sticky = BTreeMap::new();
    let mut explicit = HashSet::new();
    let mut clean_ranges = Vec::new();
    let mut collected = 0;
    let mut collect_trace = browser_tracing::span("prepaint", "ScrollPaint.CollectFragments");
    if !collect_current_fragments(
        fragments,
        retained,
        &mut nodes,
        &mut offsets,
        &mut sticky,
        &mut dirty_offsets,
        &mut dirty_sticky,
        &mut explicit,
        &mut clean_ranges,
        &mut collected,
    ) || collected != retained.fragments.len()
    {
        if browser_tracing::profile_input() {
            eprintln!(
                "scroll-paint-reject stage=fragment-validation collected={} retained={} explicit={} clean_ranges={}",
                collected,
                retained.fragments.len(),
                explicit.len(),
                clean_ranges.len()
            );
        }
        return Err(FragmentChanged);
    }
    collect_trace.set("fragments", retained.fragments.len() as f64);
    collect_trace.set(
        "visited_fragments",
        (explicit.len() + clean_ranges.len()) as f64,
    );
    collect_trace.set("clean_subtrees", clean_ranges.len() as f64);
    drop(collect_trace);
    // These layers are recorded in the owning box-decoration record. Until
    // they are promoted to Chromium's dedicated scrolling/fixed background
    // chunk, their phase is a function of the current scroll offsets. Reject
    // the property-only path so Paint re-records exact geometry instead of
    // reusing a tile phase from the preceding scroll position.
    let recorded_offsets = prepaint.property_node_store.scroll_offsets();
    let scroll_changed = offsets.iter().any(|(owner, current)| {
        recorded_offsets
            .get(owner)
            .is_some_and(|recorded| recorded != current)
    });
    // A scroll transaction cannot publish the old property tree as a
    // successful retained update.  This also catches a stale/missing source
    // owner directory: Chromium falls back to the ordinary PrePaint/Paint
    // walk when it cannot bind the changed ScrollableArea to its paint
    // property node.
    if !scroll_changed {
        return Err(PropertyChanged);
    }
    if retained.has_scroll_dependent_background {
        if browser_tracing::profile_input() {
            eprintln!("scroll-paint-reject stage=scroll-dependent-background");
        }
        browser_tracing::instant("paint_reuse", "ScrollPaintReuseRejected", &[("stage", 4.0)]);
        return Err(FragmentChanged);
    }
    let property_trace = browser_tracing::span("prepaint", "ScrollPaint.UpdateScrollTranslations");
    let updates = prepaint
        .property_node_store
        .retained_scroll_update(&offsets, &sticky)
        .ok_or_else(|| {
            browser_tracing::instant("paint_reuse", "ScrollPaintReuseRejected", &[("stage", 5.0)]);
            PropertyChanged
        })?;
    // Chromium's PrePaint updates the ScrollTranslation and StickyTranslation
    // nodes in place before Paint decides what to repaint. The coverage
    // proofs below map the current (updated) nodes against the recorded world
    // values captured with the retained state; a rejection is followed by the
    // ordinary lifecycle, which computes these same values.
    // A StickyTranslation value changed in place moves the cull rects PrePaint
    // mapped through it (CullRectUpdater::PaintPropertiesChanged); a
    // scroll-only update keeps them, as Chromium's scroll keeps the
    // descendants' FragmentData.
    let changes_sticky_values = updates
        .iter()
        .any(|update| update.ChangesNonScrollTranslation());
    let store = &mut prepaint.property_node_store;
    paint_artifact::property_cell::with_writer(|writer| store.ApplyRetainedScrollUpdate(writer, &updates));
    if changes_sticky_values {
        prepaint.PropertyValuesChangedOutsideWalk();
    }
    drop(property_trace);
    let viewport_clip = prepaint.property_node_store.viewport_clip().cloned();
    let artifact_to_device_scale = fragments
        .Cursor()
        .DocumentResources()
        .map_or(1.0, |resources| resources.ArtifactToDeviceScale());
    if !artifact_to_device_scale.is_finite() || artifact_to_device_scale <= 0.0 {
        return Err(UnsupportedTransform);
    }
    let mut worlds = BTreeMap::new();
    let mut masks = BTreeMap::new();
    for mask in &retained.masks {
        let transform = &mask.transform;
        let world = world_transform(transform, &mut worlds);
        let (rect, _) = rebase_rect(mask.recorded_rect, &mask.recorded_world, &world)
            .ok_or(UnsupportedTransform)?;
        masks.insert(mask.effect_id, rect);
    }
    let mut mask_cache = BTreeMap::new();
    let mut clip_cache = BTreeMap::new();
    // A cull rect only proves coverage for records that Paint actually
    // emitted. Layout ink outside the old cull has no backing display item;
    // once scrolling exposes it, recording a normal Paint artifact is the
    // only valid result. This is the retained-paint equivalent of Blink's
    // CullRectUpdater invalidating a cached subsequence at the interest edge.
    for old in &retained.fragments {
        let Some(local_rect) = old.unrecorded_visual_rect else {
            continue;
        };
        let state = &old.properties.clone();
        let world = property_world(&state, &mut worlds).ok_or(UnsupportedTransform)?;
        let rect =
            MapRectWithTransforms(local_rect, &[world], false).ok_or(UnsupportedTransform)?;
        let output = visible_output(
            &state,
            &masks,
            &mut mask_cache,
            viewport_clip.as_ref(),
            &mut worlds,
            &mut clip_cache,
            0.0,
        )
        .ok_or(UnsupportedTransform)?;
        if output.is_none_or(|clip| !intersection(rect, clip).is_empty()) {
            if browser_tracing::profile_input() {
                eprintln!(
                    "scroll-paint-reject stage=unrecorded-visible rect={rect:?} output={output:?}"
                );
            }
            return Err(CoverageExceeded);
        }
    }
    // GeometryMapper maps once per property-tree state. Capture grouped the
    // equivalent retained client predicates during Paint, so the common path
    // also proves their shared cull enclosure once instead of redoing the same
    // map/rebase for every Fragment.
    let coverage_fragments: usize = retained
        .coverage_groups
        .iter()
        .map(|group| group.members.len())
        .sum();
    let mut coverage_trace = browser_tracing::span("paint_reuse", "ScrollPaint.ValidateCoverage");
    for group in &retained.coverage_groups {
        let state = &group.properties.clone();
        let world = property_world(&state, &mut worlds).ok_or(UnsupportedTransform)?;
        let exact = visible_output(
            &state,
            &masks,
            &mut mask_cache,
            viewport_clip.as_ref(),
            &mut worlds,
            &mut clip_cache,
            0.0,
        )
        .ok_or(UnsupportedTransform)?
        .ok_or(CoverageExceeded)?;
        let fringe = visible_output(
            &state,
            &masks,
            &mut mask_cache,
            viewport_clip.as_ref(),
            &mut worlds,
            &mut clip_cache,
            (1.0 / artifact_to_device_scale).max(1.0),
        )
        .ok_or(UnsupportedTransform)?
        .ok_or(CoverageExceeded)?;
        let exact =
            rebase_rect(exact, &world, &group.recorded_world).ok_or(UnsupportedTransform)?;
        let fringe =
            rebase_rect(fringe, &world, &group.recorded_world).ok_or(UnsupportedTransform)?;
        if group
            .recorded_visible_intersection
            .is_some_and(|visible| contains(visible, exact.0, exact.1))
            || contains(group.recorded_cull_intersection, fringe.0, fringe.1)
        {
            continue;
        }
        // Mixed exact/cull coverage cannot be represented by one intersection.
        // Preserve the original member predicate as the uncommon fallback.
        for &(covered, visible) in &group.members {
            if visible.is_some_and(|visible| contains(visible, exact.0, exact.1)) {
                continue;
            }
            if !contains(covered, fringe.0, fringe.1) {
                if browser_tracing::profile_input() {
                    eprintln!("scroll-paint-reject stage=coverage old_cull={covered:?} old_visible={visible:?} required={:?} world={:?}",
                        fringe.0, world.values);
                }
                return Err(CoverageExceeded);
            }
        }
    }
    coverage_trace.set("fragments", coverage_fragments as f64);
    coverage_trace.set("property_states", retained.coverage_groups.len() as f64);
    coverage_trace.set("recorded_spaces", retained.coverage_groups.len() as f64);
    drop(coverage_trace);

    // Scrollbar thumb geometry is real scroll-dependent recorded content.
    // Re-record only overflow controls, retaining every other drawing record.
    // Like every drawing, the new records are in their chunk's local property
    // space (the owner's LocalBorderBoxProperties); the scroll changed only
    // property node values, so old and new records share one basis and no
    // re-basing is needed. Only overflow-control IDs can be produced here. Build their directory
    // lazily, without allocating entries for the page's ordinary records.
    let mut old_record_indices: Option<BTreeMap<(u64, u32, u8), usize>> = None;
    let mut replacements: Vec<(
        usize,
        Vec<DisplayItem>,
        Option<paint_artifact::ScrollbarDisplayItemData>,
    )> = Vec::new();
    let scrollbar_trace = browser_tracing::span("paint_record", "ScrollPaint.UpdateScrollbars");
    for (old, f) in retained.fragments.iter().zip(&nodes) {
        let Some(f) = f else {
            continue;
        };
        if f.OverflowControls().is_none() || f.ViewHidden() {
            continue;
        }
        let geometry = old.controls.as_ref().ok_or(ScrollbarChanged)?;
        // Record controls at the owner's local PaintOffset. No PrePaint walk
        // ran since the capture (PrePaintConsumedSinceRecording rejects it),
        // so the occurrence's FragmentData still holds the paint offset and
        // property states the capture recorded; scroll translations were
        // updated in place above.
        let mut controls = PaintRecording::default();
        let mut paint_context = paint_context::PaintContext::WithCaret(&mut controls, None);
        paint_context.BindPainterRegistry(painters);
        let context = RefCell::new(paint_context);
        (painters.paint_overflow_controls)(
            paint_object::PaintObject::FromCursor(f.Cursor(), Default::default()),
            &paint_info::PaintInfo::new(&context, geometry.phase),
        );
        drop(context);
        let access = artifact_access();
        for record in controls.display_items.get(&access) {
            let key = (record.id.client_id, record.id.fragment, record.id.r#type.0);
            let indices = old_record_indices.get_or_insert_with(|| {
                artifact
                    .display_items
                    .get(&access)
                    .iter()
                    .enumerate()
                    .filter(|(_, record)| {
                        [
                            DisplayItemIdType::kScrollbarHorizontal,
                            DisplayItemIdType::kScrollbarVertical,
                            DisplayItemIdType::kScrollCorner,
                        ]
                        .contains(&record.id.r#type)
                    })
                    .map(|(i, record)| {
                        (
                            (record.id.client_id, record.id.fragment, record.id.r#type.0),
                            i,
                        )
                    })
                    .collect()
            });
            let Some(&index) = indices.get(&key) else {
                // A previously culled offscreen scrollbar has no old record.
                // It may remain unrecorded only while it cannot be displayed.
                // Its visual rect is in the owner's LocalBorderBoxProperties
                // transform space; map it by that node's current world.
                let state = &old.properties;
                let current_world =
                    property_world(state, &mut worlds).ok_or(UnsupportedTransform)?;
                let rect = MapRectToRoot(record.visual_rect, &[current_world])
                    .ok_or(UnsupportedTransform)?;
                let output = visible_output(
                    state,
                    &masks,
                    &mut mask_cache,
                    viewport_clip.as_ref(),
                    &mut worlds,
                    &mut clip_cache,
                    0.0,
                )
                .ok_or(UnsupportedTransform)?;
                let visible = output.is_none_or(|clip| !intersection(rect, clip).is_empty());
                if visible {
                    return Err(ScrollbarChanged);
                }
                continue;
            };
            let before = &artifact.display_items.get(&access)[index];
            let before_ops = before.RecordOps(artifact);
            if record.RecordOps(&controls).len() != before_ops.len() {
                return Err(ScrollbarChanged);
            }
            let mut ops = record.RecordOps(&controls).to_vec();
            for (op, before) in ops.iter_mut().zip(before_ops)
            {
                if op.r#type != before.r#type {
                    return Err(ScrollbarChanged);
                }
                op.phase = before.phase;
            }
            // ScrollbarDisplayItem owns cc-facing state in addition to its
            // PaintRecord. Chromium re-records the whole display item here;
            // retaining the old payload would discard native painted opacity,
            // resource invalidation and theme geometry while only moving the
            // thumb's fallback drawing ops.
            replacements.push((index, ops, record.scrollbar.clone()));
        }
    }
    drop(scrollbar_trace);
    let publish_trace = browser_tracing::span("paint_commit", "ScrollPaint.PublishProperties");
    let mut result = ScrollPropertyUpdate::default();
    // Chunk property states, display-item scroll translations and the
    // compositor viewport name the resident nodes updated in place above;
    // only the cached-subsequence flag changes. The chunk list is shared with
    // the artifact Layerize and the compositor still hold; after the first
    // retained scroll every flag is already set, so read before writing
    // instead of copying the whole list on each scroll step.
    if artifact
        .chunks
        .get(&artifact_access())
        .iter()
        .any(|chunk| !chunk.is_moved_from_cached_subsequence)
    {
        for chunk in artifact.chunks.make_mut().iter_mut() {
            chunk.is_moved_from_cached_subsequence = true;
        }
    }
    for (index, ops, scrollbar) in replacements {
        let record = &mut artifact.display_items.make_mut()[index];
        let mut changed = false;
        if record.scrollbar != scrollbar {
            record.scrollbar = scrollbar;
            changed = true;
        }
        let access = artifact_access();
        let record = &artifact.display_items.get(&access)[index];
        if record.RecordOps(artifact) != ops.as_slice() {
            if record.record_source.is_some() {
                // A drawing moved in from the cache shares its record
                // allocation with earlier recordings: give it its own record.
                let range = 0..ops.len();
                artifact.display_items.make_mut()[index].record_source = Some(paint_artifact::RecordSource {
                    ops: std::sync::Arc::new(artifact.items.adopt(ops)),
                    range,
                });
            } else {
                let (record_begin, record_end) = (record.record_begin, record.record_end);
                std::sync::Arc::make_mut(&mut artifact.items)[record_begin..record_end]
                    .clone_from_slice(&ops);
            }
            changed = true;
        }
        if changed {
            result.updated_scrollbar_records += 1;
        }
    }
    if result.updated_scrollbar_records != 0 {
        artifact.recording_revision = foundation::NewUniqueObjectId();
    }
    let retained_fragment_count = retained.fragments.len();
    drop(publish_trace);
    // This path's own scrollbar re-recording is not a full Paint: the
    // retained coverage stays the baseline for the next scroll.
    if let Some(state) = retained_scroll_state.as_mut() {
        state.recording_revision = artifact.recording_revision;
    }
    if let Some(started) = started {
        eprintln!("scroll-prepaint-direct ms={:.3} checked_fragments={} rebuilt_prepaint_nodes=0 updated_chunks={} updated_scrollbar_records={}",
            started.elapsed().as_secs_f64() * 1000.0, retained_fragment_count,
            result.updated_chunks, result.updated_scrollbar_records);
    }
    Ok(result)
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    #[test]
    fn retained_affine_coverage_uses_translation_without_inverse_aabb() {
        let mut recorded = TransformMatrix::default();
        recorded.values[0] = 0.8;
        recorded.values[1] = 0.6;
        recorded.values[4] = -0.6;
        recorded.values[5] = 0.8;
        recorded.values[12] = 900.0;
        recorded.values[13] = 2000.0;
        let mut scrolled = recorded;
        scrolled.values[13] -= 64.5;
        let cull = PaintRect {
            x: 50.0,
            y: 100.0,
            width: 300.0,
            height: 400.0,
        };
        let (current, _) = rebase_rect(cull, &recorded, &scrolled).unwrap();
        assert_eq!(current, PaintRect { y: 35.5, ..cull });
        let (back, error) = rebase_rect(current, &scrolled, &recorded).unwrap();
        assert_eq!(back, cull);
        assert!(contains(cull, back, error));
        let too_far = PaintRect {
            y: current.y - 1.0,
            ..current
        };
        let (required, error) = rebase_rect(too_far, &scrolled, &recorded).unwrap();
        assert!(!contains(cull, required, error));
        scrolled.values[0] += 0.01;
        assert!(rebase_rect(current, &scrolled, &recorded).is_none());
    }
}
