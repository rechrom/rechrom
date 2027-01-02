#![allow(non_snake_case)]

//! PaintLayerPainter over Layout's PaintLayer tree and the fragment cursor.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: third_party/blink/renderer/core/paint/paint_layer_painter.cc
//! Source: third_party/blink/renderer/core/paint/box_fragment_painter.cc
//!         (PaintObject, PaintBlockChildren, PaintInlineItems)
//! Source: third_party/blink/renderer/core/paint/frame_painter.cc,
//!         embedded_content_painter.cc
//!
//! A painter paints one PaintLayer over the FragmentData list of its
//! LayoutObject (FragmentDataIterator; one fragment cursor per FragmentData):
//! each phase of its own through BoxFragmentPainter once per fragment
//! (PaintLayerPainter::PaintWithPhase -> PaintFragmentWithPhase), its child
//! layers once through the PaintLayer stacking lists
//! (PaintLayerPaintOrderIterator), and the non-layer descendants through
//! each fragment cursor's children in fragment order, skipping those that
//! paint as their own layer. Every painted object is a `PaintObject` built
//! from its fragment cursor, FragmentData and the walk context (the
//! PaintInfo cull rect, the in-flight PaintLayer paint result).

use std::cell::{Cell, RefCell};

use layout::result::FragmentKind;
use layout::result::{FragmentPaintData, PaintFragmentCursor};
use layout::queries::paint_layer::PaintLayer;

use crate::ignore_paint_timing_scope::IgnorePaintTimingScope;
use crate::paint_context::PaintContext;
use crate::paint_info::PaintInfo;
use paint_painter_base::PainterRegistry;
use crate::paint_layer_paint_order_iterator::{PaintLayerIteration, PaintLayerPaintOrderIterator};
use crate::pre_paint_tree_walk::PrePaintTreeWalk;
use crate::PaintPhase;
use crate::PaintRect;
use paint_artifact::paint_flags::{PaintFlag, PaintFlags};
use paint_artifact::paint_property_tree::{PropertyTreeState, TransformPaintPropertyNode};
use paint_input_types::layout_input::TransformMatrix;
use paint_painter_base::svg_context_paints::SvgContextPaints;
use paint_artifact::PaintResult;
use paint_artifact::{
    paint_chunker::DisplayItemClientInfo, PaintHitTestOpaqueness, ScopedPaintChunkProperties,
    SubsequenceRecorder,
};
use paint_painter_base::{
    object_painter::GetHitTestOpaqueness,
    paint_object::{PaintObject, PaintWalkContext, ResolvedFragment},
    scoped_paint_state::ContentsVisualRect,
    FragmentDisplayItemClientInfo as _, ObjectPaintChunkProperties,
};

/// LayoutEmbeddedContent::ChildFrameView, as EmbeddedContentPainter reaches
/// a same-Page child LocalFrameView to paint it (embedded_content_painter.cc,
/// LocalFrameView::Paint -> FramePainter::Paint): the root fragment of the
/// frame embedded by the object whose DisplayItemClient is `owner_client`,
/// and whether that frame is cross-origin to its parent.
pub trait LocalFrameRoots {
    fn LocalFrameRoot(&self, owner_client: u64) -> Option<(PaintFragmentCursor<'_>, bool)>;
}

impl LocalFrameRoots for PrePaintTreeWalk {
    fn LocalFrameRoot(&self, owner_client: u64) -> Option<(PaintFragmentCursor<'_>, bool)> {
        let view = self.LocalFrameView(owner_client)?;
        Some((view.Root(), view.CrossOriginToParent()))
    }
}

// Source: core/paint/paint_layer_painter.cc:167-190
// (PaintedOutputInvisible(const ComputedStyle&)), over the layer object's
// live style (`fragment.Style()`, the LayoutObject's `StyleRef()`). A
// fragment without a live style paints.
fn PaintedOutputInvisible(fragment: &FragmentPaintData) -> bool {
    let Some(style) = fragment.Style() else {
        return false;
    };
    if style.HasBackdropFilter() {
        return false;
    }
    // Always paint when 'will-change: opacity' is present, or while opacity
    // animates.
    if style.HasWillChangeProperty(style_values::CSSPropertyID::kOpacity)
        || style.HasCurrentOpacityAnimation()
    {
        return false;
    }
    // kMinimumVisibleOpacity: 0.0004f < 1/2048.
    style.Opacity() < 0.0004
}

// Source: core/paint/paint_layer_painter.cc:310-318. Layout exports the exact
// ancestor-layer answer that Chromium computes inside its stacking-context
// scope (PaintLayer::InvisibleForPositionVisibility /
// HasAncestorInvisibleForPositionVisibility).
fn HiddenForPositionVisibility(
    facts_are_authoritative: bool,
    invisible_for_position_visibility: bool,
    has_ancestor_invisible_for_position_visibility: bool,
) -> bool {
    facts_are_authoritative
        && (invisible_for_position_visibility || has_ancestor_invisible_for_position_visibility)
}

// Source: core/paint/paint_layer_painter.cc:289-295,300-302.
fn ShouldSkipForLayout(fragment: &FragmentPaintData) -> bool {
    (fragment.paint.NeedsLayout() && !fragment.paint.ChildLayoutBlockedByDisplayLock())
        || fragment.paint.IsFragmentLessBox()
}

// FilterOperations::HasReferenceFilter (core/style/filter_operations.cc:63-112)
// over the layer object's live filter and backdrop-filter.
fn HasReferenceFilter(fragment: &FragmentPaintData) -> bool {
    fragment.Style().is_some_and(|style| {
        style.Filter().HasReferenceFilter() || style.BackdropFilter().HasReferenceFilter()
    })
}

fn HasCanvasChildState(properties: &PropertyTreeState) -> bool {
    paint_artifact::property_cell::with_access(|access| properties.effect.HasCanvasChildState(access))
}

/// Concatenates `object`'s own transform slot matrices onto `transform`,
/// outside to inside, as ScopedSVGTransformState carries the SVG context
/// paints into the object's local space: PaintOffsetTranslation,
/// StickyTranslation, the CSS transform nodes, the SVG local transform and
/// the text-combine scale. ElementCanvasTransform is excluded (it moves the
/// object's property placement, never its child-record pixels).
fn ConcatOwnTransformSlots(object: PaintObject<'_, '_>, transform: &mut TransformMatrix) {
    let Some(properties) = object.FragmentData().and_then(|data| data.PaintProperties()) else {
        return;
    };
    let nodes = properties
        .PaintOffsetTranslation()
        .into_iter()
        .chain(properties.StickyTranslation())
        .chain(properties.CSSTransformPropertiesOutsideToInside())
        .chain(properties.SvgLocalTransform())
        .chain(properties.TextCombineTransform());
    paint_artifact::property_cell::with_access(|access| {
        for node in nodes {
            let node: &TransformPaintPropertyNode = node;
            // Each slot contributes its matrix about its own origin
            // (TransformPaintPropertyNode::MatrixWithOriginApplied).
            let local = paint_artifact::geometry_mapper::MatrixWithOriginApplied(
                node.Matrix(access),
                node.Origin(access),
            );
            *transform = crate::geometry_mapper::MultiplyTransforms(transform, &local);
        }
    });
}

/// The SVG context paints `object`'s children paint with: `paints` carried
/// through the object's ReplacedContentTransform (an SVG root's viewBox
/// mapping), the transform between its border box and its contents.
fn ContentsSvgContextPaints<'s>(
    object: PaintObject<'_, '_>,
    paints: &SvgContextPaints<'s>,
) -> Option<SvgContextPaints<'s>> {
    let replaced = object
        .FragmentData()
        .and_then(|data| data.PaintProperties())
        .and_then(|properties| properties.ReplacedContentTransform())?;
    let mut result = *paints;
    paint_artifact::property_cell::with_access(|access| {
        result.transform =
            crate::geometry_mapper::MultiplyTransforms(&result.transform, replaced.Matrix(access));
    });
    Some(result)
}

/// Whether `object` owns a transform-scope slot (the property-tree form of
/// the former flat `applies_transform`).
fn OwnsTransformSlot(object: PaintObject<'_, '_>) -> bool {
    object
        .FragmentData()
        .and_then(|data| data.PaintProperties())
        .is_some_and(|properties| {
            properties.PaintOffsetTranslation().is_some()
                || properties.StickyTranslation().is_some()
                || properties.ElementCanvasTransform().is_some()
                || properties.TextCombineTransform().is_some()
                || properties.HasCSSTransformPropertyNode()
                || properties.SvgLocalTransform().is_some()
        })
}

fn FragmentRect(rect: paint_input_types::FragmentPaintRect) -> PaintRect {
    PaintRect {
        x: rect.offset.x,
        y: rect.offset.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

fn Intersects(a: PaintRect, b: PaintRect) -> bool {
    !a.intersection(b).is_empty()
}

/// Source: `paint_layer_painter.cc:369-410` and `ContentsVisualRect():192-208`.
///
/// The layer's FragmentData supplies the cull rects (CullRectUpdater) and
/// PaintOffset; LayoutBox supplies its stitched contents overflow.
/// `known_to_clip_subtree_to_padding_box` is
/// PaintLayer::KnownToClipSubtreeToPaddingBox.
fn CullAdmission(
    layer: PaintObject<'_, '_>,
    mut should_paint_content: bool,
    known_to_clip_subtree_to_padding_box: bool,
) -> (PaintResult, bool, bool) {
    let fragment = layer.Fragment().expect("painted layer has a fragment");
    if fragment.paint.PaintLayerIsFragmented()
        || (fragment.paint.IsLayoutView() && fragment.paint.IsPrinting())
        || HasCanvasChildState(layer.properties())
        || fragment.paint.IsInclusiveDescendantOfUnboundedElement()
    {
        return (
            PaintResult::kMayBeClippedByCullRect,
            should_paint_content,
            false,
        );
    }

    let (Some(visual_rect), Some(self_cull_rect)) = (
        fragment.paint.PaintLayerFirstFragmentVisualRect(),
        layer.self_cull_rect(),
    ) else {
        // Hand-built fragments and incomplete lifecycle input retain the
        // pre-existing admission. Chromium layers always export both values.
        return (PaintResult::kFullyPainted, should_paint_content, false);
    };
    let mut visual_rect = FragmentRect(visual_rect);
    // Source: PaintLayerPainter::FirstFragmentVisualRect(). Layout exports
    // the local virtual overflow; apply this PrePaint pass's FragmentData
    // paint offset here, after property-tree construction, as Chromium does.
    // The cull rect is in the LOCAL border box property space
    // (CullRectUpdater), so the rect moves by FragmentData::PaintOffset().
    let paint_offset = layer.LocalPaintOffset();
    visual_rect.x += paint_offset.x;
    visual_rect.y += paint_offset.y;
    let self_intersects = Intersects(self_cull_rect, visual_rect);
    let mut result = if self_cull_rect.contains(visual_rect) {
        PaintResult::kFullyPainted
    } else {
        PaintResult::kMayBeClippedByCullRect
    };

    let contents_intersects = if fragment.paint.IsLayoutBox() {
        if let (Some(contents), Some(contents_cull_rect)) =
            (ContentsVisualRect(layer), layer.cull_rect())
        {
            if !contents_cull_rect.contains(contents) {
                result = PaintResult::kMayBeClippedByCullRect;
            }
            Intersects(contents_cull_rect, contents)
        } else {
            true
        }
    } else {
        self_intersects
    };

    if !self_intersects && !contents_intersects {
        if known_to_clip_subtree_to_padding_box {
            return (PaintResult::kMayBeClippedByCullRect, false, true);
        }
        should_paint_content = false;
    }
    (result, should_paint_content, false)
}

/// BoxFragmentPainter::PaintFragment, skipping its ShouldPaint test when the
/// walk's own gate already admitted this object with this PaintInfo.
fn PaintGatedFragment(object: PaintObject<'_, '_>, paint_info: &PaintInfo<'_, '_>, admitted: bool) {
    let painters = paint_info.Painters();
    if admitted {
        painters.Box().PaintBoxFragmentAdmitted(object, paint_info);
    } else {
        painters.Box().PaintBoxFragment(object, paint_info);
    }
}

/// Source: paint_layer_painter.cc:250-254. `paint_layer.FirstChild() &&
/// (FirstChild()->FirstChild() || FirstChild()->NextSibling())` over the
/// PaintLayer tree: whether the layer has at least two descendant layers.
fn HasTwoDescendantPaintLayers(layer: &PaintLayer) -> bool {
    let Some(first) = (unsafe { layer.FirstChild().as_ref() }) else {
        return false;
    };
    !first.FirstChild().is_null() || !first.NextSibling().is_null()
}

/// Source: `paint_layer_painter.cc:221-235,239-284`.
///
/// These source branches cover property boundaries, non-trivial descendant
/// layer trees, compositor hit-test opaqueness and sparse merged bounds
/// without creating proxy scopes. `supports_subsequence_caching` is
/// PaintLayer::SupportsSubsequenceCaching.
/// Special recording preserves source's kOmitCompositingInfo cache exclusion.
fn ShouldCreateSubsequence(
    layer: PaintObject<'_, '_>,
    paint_layer: Option<&PaintLayer>,
    supports_subsequence_caching: bool,
    context: &RefCell<PaintContext<'_>>,
    paint_flags: PaintFlags,
) -> bool {
    let fragment = layer.Fragment().expect("painted layer has a fragment");
    if fragment.paint.IsPrinting()
        || paint_flags & PaintFlag::kOmitCompositingInfo != 0
        || context.borrow().IsSkippingCache()
        || !supports_subsequence_caching
    {
        return false;
    }
    if context.borrow().NumNewChunks() > 0
        && !context
            .borrow()
            .LastChunkPropertiesSameNodes(layer.properties())
    {
        return true;
    }
    if paint_layer.is_some_and(HasTwoDescendantPaintLayers) {
        return true;
    }
    if context.borrow().NumNewChunks() > 0 {
        let transparent_to_hit_test =
            GetHitTestOpaqueness(fragment) == PaintHitTestOpaqueness::Transparent;
        if transparent_to_hit_test
            != context
                .borrow()
                .CurrentChunkIsNonEmptyAndTransparentToHitTest()
        {
            return true;
        }
        if let (Some(last_bounds), Some(visual_rect), Some(resources)) = (
            context.borrow().LastChunkBounds(),
            fragment.paint.PaintLayerFirstFragmentVisualRect(),
            layer.DocumentResources(),
        ) {
            let visual_rect = FragmentRect(visual_rect);
            let mut merged_bounds = last_bounds;
            merged_bounds.union(visual_rect);
            let area = |rect: PaintRect| rect.width * rect.height;
            let device_pixel_ratio = resources.device_pixel_ratio;
            if area(merged_bounds)
                > 10000.0 * device_pixel_ratio * device_pixel_ratio
                    + area(last_bounds)
                    + area(visual_rect)
            {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------
// PaintLayerPainter.
// ---------------------------------------------------------------------------

/// One painted occurrence of a layer after its first: the first
/// FragmentItem or box fragment of a further FragmentData, or a further
/// FragmentItem of a LayoutInline sharing the preceding FragmentData
/// (InlineBoxFragmentPainter::PaintAllFragments,
/// inline_box_fragment_painter.cc).
struct LayerOccurrence<'a> {
    fragment: ResolvedFragment<'a>,
    shares_fragment_data: bool,
}

/// The painted occurrences of one FragmentData: its first fragment cursor,
/// then, for a LayoutInline, the further items of the same LayoutObject in
/// the same container fragment (PaintAllFragments'
/// `cursor.MoveToNextForSameLayoutObject()` loop).
fn PushOccurrences<'a>(
    occurrences: &mut Vec<LayerOccurrence<'a>>,
    first: PaintFragmentCursor<'a>,
    first_is_pushed: bool,
) {
    if !first_is_pushed {
        occurrences.push(LayerOccurrence {
            fragment: ResolvedFragment::new(first),
            shares_fragment_data: false,
        });
    }
    occurrences.extend(first.NextItemsForSameLayoutObject().map(|item| LayerOccurrence {
        fragment: ResolvedFragment::new(item),
        shares_fragment_data: true,
    }));
}

/// One recording root. The caller owns the controller and its cache. The
/// implementation owns phase order, child layers and embedded frame traversal.
// Kept: Blink FramePainter::Paint and special paints enter PaintLayerPainter::Paint.
pub trait IPaintLayerPainter {
    fn Paint(
        &self,
        root: PaintFragmentCursor<'_>,
        context: &RefCell<PaintContext<'_>>,
        frames: &dyn LocalFrameRoots,
        flags: PaintFlags,
    ) -> PaintResult;
}

/// The default instance is stateless. Each entry borrows the current Layout
/// and PrePaint owners for just this walk, including nested SVG recordings.
pub struct PaintLayerPainter;

impl IPaintLayerPainter for PaintLayerPainter {
    fn Paint(
        &self,
        root: PaintFragmentCursor<'_>,
        context: &RefCell<PaintContext<'_>>,
        frames: &dyn LocalFrameRoots,
        flags: PaintFlags,
    ) -> PaintResult {
        LayerWalk::new(root, context, Some(frames), flags).Paint()
    }
}

struct LayerWalk<'a, 'c, 'o> {
    /// The layer's first fragment (FirstFragment()): a PhysicalBoxFragment of
    /// `paint_layer_`'s LayoutObject, a frame's LayoutView, or an SVG
    /// resource subtree root; its sidecar and FragmentData resolved once for
    /// the painter's lifetime.
    layer: ResolvedFragment<'a>,
    /// The layer's further painted occurrences in FragmentData order (a
    /// fragmented LayoutObject, FragmentDataIterator); empty when
    /// unfragmented and not a multi-item LayoutInline. A LayoutInline
    /// layer lists every FragmentItem of each FragmentData, as
    /// InlineBoxFragmentPainter::PaintAllFragments paints them all within
    /// that FragmentData's paint state; `shares_fragment_data` marks an item
    /// after the first of its FragmentData.
    more_fragments: Vec<LayerOccurrence<'a>>,
    /// Chromium's `paint_layer_`. None for an SVG resource root.
    paint_layer: Option<&'a PaintLayer>,
    context: &'c RefCell<PaintContext<'o>>,
    /// The child LocalFrameViews EmbeddedContentPainter paints.
    frames: Option<&'a dyn LocalFrameRoots>,
    paint_flags: PaintFlags,
    /// The in-flight PaintLayer::PreviousPaintResult this painter seeds and
    /// ScopedBoxContentsPaintState downgrades, written to the PaintLayer at
    /// the end of Paint (paint_layer_painter.cc:412-424,589-596).
    previous_paint_result: Cell<PaintResult>,
}

impl<'a, 'c, 'o> LayerWalk<'a, 'c, 'o> {
    /// LocalFrameView::PaintTree / FramePainter::Paint: the painter of a
    /// frame's root layer (`root` is its LayoutView fragment), or of an SVG
    /// resource subtree root.
    fn new(
        root: PaintFragmentCursor<'a>,
        context: &'c RefCell<PaintContext<'o>>,
        frames: Option<&'a dyn LocalFrameRoots>,
        paint_flags: PaintFlags,
    ) -> Self {
        Self {
            layer: ResolvedFragment::new(root),
            more_fragments: Vec::new(),
            paint_layer: root.OwnPaintLayer(),
            context,
            frames,
            paint_flags,
            previous_paint_result: Cell::new(PaintResult::kMayBeClippedByCullRect),
        }
    }

    /// PaintLayerPainter(*child): the painter of a child PaintLayer over its
    /// LayoutObject's FragmentData list (FragmentDataIterator,
    /// paint_layer_painter.cc PaintWithPhase), wherever in the fragment tree
    /// those fragments are (an out-of-flow layer's lie below its containing
    /// block, not below the stacking context that lists it). None for a
    /// layer without a fragment. An atomic inline's box fragment shares the
    /// FragmentData of the FragmentItem PrePaint walked it through.
    fn ChildPainter(&self, child: &'a PaintLayer) -> Option<Self> {
        let mut fragments = self
            .layer
            .cursor
            .FragmentsForLayoutObject(child.GetLayoutObject());
        let first = fragments.next()?;
        let mut more_fragments = Vec::new();
        PushOccurrences(&mut more_fragments, first, true);
        for fragment in fragments {
            PushOccurrences(&mut more_fragments, fragment, false);
        }
        Some(Self {
            layer: ResolvedFragment::new(first),
            more_fragments,
            paint_layer: Some(child),
            context: self.context,
            frames: self.frames,
            paint_flags: self.paint_flags,
            previous_paint_result: Cell::new(PaintResult::kMayBeClippedByCullRect),
        })
    }

    /// The painted object of each of the layer's fragments in FragmentData
    /// order, as PaintLayerPainter::PaintWithPhase iterates them and
    /// PaintFragmentWithPhase paints each in its own LocalBorderBoxProperties
    /// (paint_layer_painter.cc:752-786, 812-848). The first fragment paints
    /// in the chunk state the caller already installed for it; each further
    /// FragmentData enters its own `item_type` chunk scope. The further
    /// FragmentItems of a LayoutInline paint in the scope of the
    /// FragmentData they share, as InlineBoxFragmentPainter::
    /// PaintAllFragments paints every item under one ScopedPaintState
    /// (inline_box_fragment_painter.cc).
    fn ForEachFragment(
        &self,
        item_type: crate::display_item_id::DisplayItemIdType,
        mut paint: impl FnMut(PaintObject<'_, 'static>),
    ) {
        paint(self.LayerObject());
        let mut fragment_properties = None;
        for occurrence in &self.more_fragments {
            let object = occurrence.fragment.Object(self.LayerWalk());
            if !occurrence.shares_fragment_data {
                // Close the previous FragmentData's scope before entering
                // the next one; the scopes restore their predecessor.
                drop(fragment_properties.take());
                fragment_properties = Some(paint_artifact::ScopedPaintChunkProperties::layer(
                    self.context,
                    object,
                    item_type,
                ));
            }
            paint(object);
        }
        drop(fragment_properties);
    }

    /// PaintLayer::SetPreviousPaintResult (paint_layer.cc:2827-2832), written
    /// by PaintLayerPainter::Paint, after the in-flight value. The source
    /// skips the PaintLayer write while CullRectUpdater::IsOverridingCullRects();
    /// in Rechrom only the special recordings (drag images, resource
    /// subtrees) override cull rects, and they all paint with
    /// kOmitCompositingInfo.
    fn SetPreviousPaintResult(&self, result: PaintResult) {
        self.previous_paint_result.set(result);
        if self.paint_flags & PaintFlag::kOmitCompositingInfo == 0 {
            if let Some(paint_layer) = self.paint_layer {
                paint_layer.SetPreviousPaintResult(result);
            }
        }
    }

    /// PaintLayer::NeedsReorderOverlayOverflowControls (paint_layer.h:
    /// 427-431), set by the owning PaintLayerStackingNode's rebuild.
    fn NeedsReorderOverlayOverflowControls(&self) -> bool {
        self.paint_layer
            .is_some_and(PaintLayer::NeedsReorderOverlayOverflowControls)
    }

    /// PaintLayer::NeedsPaintPhaseFloat / NeedsPaintPhaseDescendantOutlines
    /// (paint_layer.h:490-507), set by PaintInvalidator::UpdatePaintingLayer.
    /// An SVG resource root without a PaintLayer paints every phase.
    fn NeedsPaintPhaseFloat(&self) -> bool {
        self.paint_layer.is_none_or(PaintLayer::NeedsPaintPhaseFloat)
    }

    fn NeedsPaintPhaseDescendantOutlines(&self) -> bool {
        self.paint_layer
            .is_none_or(PaintLayer::NeedsPaintPhaseDescendantOutlines)
    }

    fn PaintInfo(&self, phase: PaintPhase) -> PaintInfo<'c, 'o> {
        PaintInfo::new_with_flags(self.context, phase, false, self.paint_flags)
    }

    /// The painter entry points bound to this recording (PaintContext).
    #[inline]
    fn Painters(&self) -> &'o PainterRegistry {
        self.context.borrow().Painters()
    }

    /// The walk context of this painter's layer object: the in-flight
    /// PaintLayer::PreviousPaintResult this painter seeds and reads, and no
    /// inherited cull rect. A PaintLayer object paints with its FragmentData
    /// cull rects (CullRectUpdater); an SVG resource root paints with an
    /// infinite cull rect (SVGObjectPainter::PaintResourceSubtree).
    fn LayerWalk(&self) -> PaintWalkContext<'_> {
        PaintWalkContext::new(None, Some(&self.previous_paint_result))
    }

    /// The painted object of this painter's layer, built from its fragment
    /// cursor, FragmentData and the walk context.
    fn LayerObject(&self) -> PaintObject<'_, 'static> {
        self.layer.Object(self.LayerWalk())
    }

    /// Whether `object` is one of this layer's own fragments.
    fn IsLayerObject(&self, object: PaintObject<'_, '_>) -> bool {
        object.Fragment().is_some_and(|fragment| {
            std::ptr::eq(fragment, self.layer.fragment)
                || self
                    .more_fragments
                    .iter()
                    .any(|occurrence| std::ptr::eq(fragment, occurrence.fragment.fragment))
        })
    }

    /// PaintLayerPainter::Paint, paint_layer_painter.cc:287-596.
    fn Paint(&self) -> PaintResult {
        self.context.borrow_mut().walk_metrics.layer_visits += 1;
        let object = self.LayerObject();
        // Source: core/paint/paint_layer_painter.cc:289-295,300-302.
        let fragment = object.Fragment().expect("painted layer has a fragment");
        if ShouldSkipForLayout(fragment) {
            self.context.borrow_mut().walk_metrics.skipped_hidden += 1;
            return PaintResult::kFullyPainted;
        }
        // The live PaintLayer facts of the layer's LayoutObject, read once.
        let facts = fragment.paint.LivePaintLayerFacts();
        let is_self_painting_layer = object.is_self_painting_layer();
        // Source: core/paint/paint_layer_painter.cc:304-308. A layer with no
        // content may still have self-painting descendants; fragment-hidden is
        // handled by the fragment painter and must not stand in for these
        // PaintLayer aggregates.
        if facts.authoritative
            && !is_self_painting_layer
            && !facts.has_self_painting_layer_descendant
        {
            self.context.borrow_mut().walk_metrics.skipped_hidden += 1;
            return PaintResult::kFullyPainted;
        }
        if HiddenForPositionVisibility(
            facts.authoritative,
            facts.invisible_for_position_visibility,
            facts.has_ancestor_invisible_for_position_visibility,
        ) {
            self.context.borrow_mut().walk_metrics.skipped_hidden += 1;
            return PaintResult::kFullyPainted;
        }
        // Source: paint_layer_painter.cc:330-333. This is Layout's actual
        // selection state, not intersection with selection geometry.
        let selection_drag_image_only = self.paint_flags & PaintFlag::kSelectionDragImageOnly != 0;
        if selection_drag_image_only && !fragment.paint.IsSelected() {
            return PaintResult::kFullyPainted;
        }
        // Source: core/paint/paint_layer_painter.cc:334-348. The document-wide
        // opacity fact is resolved once by PaintEngine from the immutable root;
        // nested layer scopes retain Chromium's exact depth/reset behavior.
        let _ignore_paint_timing = IgnorePaintTimingScope::new();
        // `paint_layer_.GetLayoutObject().StyleRef().Opacity() == 0.0f`.
        if fragment.Style().is_some_and(|style| style.Opacity() == 0.0) {
            IgnorePaintTimingScope::IncrementIgnoreDepth();
        }
        IgnorePaintTimingScope::SetIsDocumentElementInvisible(
            self.context.borrow().DocumentElementIsInvisible(),
        );
        // Source: core/paint/paint_layer_painter.cc:361-368.
        let should_paint_content = !facts.authoritative
            || (facts.has_visible_content
                && !facts.is_under_svg_hidden_container
                && is_self_painting_layer);
        let (mut result, should_paint_content, clipped_out) = CullAdmission(
            object,
            should_paint_content,
            facts.known_to_clip_subtree_to_padding_box,
        );
        if clipped_out {
            self.SetPreviousPaintResult(result);
            return result;
        }
        // ScopedBoxContentsPaintState may downgrade this while phases paint.
        // Seed it with this traversal's result rather than the previous frame.
        self.previous_paint_result.set(result);
        // Source: paint_layer_painter.cc:412-424. The scope is declared before
        // all paint-state scopes so its Drop closes the subsequence last.
        let subsequence_recorder = if should_paint_content
            && ShouldCreateSubsequence(
                object,
                self.paint_layer,
                facts.supports_subsequence_caching,
                self.context,
                self.paint_flags,
            ) {
            let client = DisplayItemClientInfo::from_paint_layer(fragment)
                .expect("subsequence requires a source PaintLayer client");
            let debug = self.context.borrow().DebugInfoEnabled().then(|| {
                (
                    fragment.paint.DisplayItemClientOwnerNodeId(),
                    fragment.paint.DisplayItemClientDebugName(),
                )
            });
            self.context.borrow_mut().walk_metrics.subsequence_layers += 1;
            if fragment.paint.PaintLayerSelfOrDescendantNeedsRepaint() {
                self.context.borrow_mut().walk_metrics.subsequence_needs_repaint += 1;
            } else {
                if let Some(cached_result) = SubsequenceRecorder::UseCachedSubsequenceIfPossible(
                    self.context,
                    fragment.paint.PaintLayerClientId(),
                    client,
                    debug.clone(),
                ) {
                    // Chromium returns PaintLayer::PreviousPaintResult(); the
                    // subsequence marker retains that same value.
                    self.SetPreviousPaintResult(cached_result);
                    return cached_result;
                }
            }
            Some(SubsequenceRecorder::new(
                self.context,
                fragment.paint.PaintLayerClientId(),
                debug,
            ))
        } else {
            None
        };
        // PaintTimelineReporter (paint_layer_painter.cc:52-116,426).
        // Both cull rejection and cached subsequences have returned.
        let _timeline = browser_tracing::enabled().then(|| {
            use browser_tracing::timeline as tl;
            let repaint = fragment.paint.PaintLayerSelfNeedsRepaint();
            let clip = object.cull_rect();
            let expanded = clip.is_some_and(|c| object.self_cull_rect().is_some_and(|r| !r.contains(c)));
            tl::paint(repaint, should_paint_content, expanded, &|| {
                let mut data = tl::json!({"frame":tl::frame().id.to_string(),
                    "nodeId":fragment.ViewNodeId(),"layerId":0});
                if let Some(name) = fragment.paint.PaintNodeName() { data["nodeName"] = name.into(); }
                if let Some(clip) = clip {
                    let offset = object.LocalPaintOffset();
                    let x = clip.x - offset.x.round();
                    let y = clip.y - offset.y.round();
                    let right = x + clip.width;
                    let bottom = y + clip.height;
                    data["clip"] = tl::json!([x,y,right,y,right,bottom,x,bottom]);
                }
                tl::json!({"data":data})
            })
        });
        // Source: core/paint/paint_layer_painter.cc:429-432. This marks chunks
        // as non-drawing while retaining their display items for later opacity
        // changes and invalidation comparison.
        let _effectively_invisible = PaintedOutputInvisible(fragment).then(|| {
            paint_artifact::ScopedEffectivelyInvisible::new(self.context)
        });
        let _layer_chunk_properties = should_paint_content.then(|| {
            paint_artifact::ScopedPaintChunkProperties::layer(
                self.context,
                object,
                crate::display_item_id::DisplayItemIdType::kLayerChunk,
            )
        });
        // Source: core/paint/paint_layer_painter.cc:457-468. Reference filters
        // must retain a property-bearing chunk even if this layer records no
        // drawing. Canvas-child forcing remains a separate unsupported branch.
        if should_paint_content
            && (HasCanvasChildState(object.properties()) || HasReferenceFilter(fragment))
        {
            self.context.borrow_mut().EnsureChunk();
        }
        // Source: paint_layer_painter.cc:640-650. PaintChildren returns early
        // without self-painting descendants or under a display lock.
        let paints_children = self.paint_layer.is_some()
            && facts.has_self_painting_layer_descendant
            && !facts.child_paint_blocked_by_display_lock;
        use crate::display_item_id::DisplayItemIdType;

        if should_paint_content && !selection_drag_image_only {
            let info = self.PaintInfo(PaintPhase::kSelfBlockBackgroundOnly);
            self.ForEachFragment(DisplayItemIdType::kLayerChunk, |object| {
                self.Painters().Box().PaintBoxFragment(object, &info);
            });
        }
        if paints_children {
            result.Include(self.PaintChildren(
                self.paint_layer.expect("painting children requires a PaintLayer"),
                PaintLayerIteration::kNegativeZOrderChildren,
            ));
        }
        if should_paint_content {
            let _foreground_properties = paint_artifact::ScopedPaintChunkProperties::layer(
                self.context,
                object,
                DisplayItemIdType::kLayerChunkForeground,
            );
            if selection_drag_image_only {
                self.PaintWithPhaseForAllFragments(
                    PaintPhase::kSelectionDragImage,
                    DisplayItemIdType::kLayerChunkForeground,
                );
            } else {
                self.PaintForegroundPhases(object);
            }
        }
        // Blink paints the self outline with LocalBorderBoxProperties, outside
        // ScopedBoxContentsPaintState (box_fragment_painter.cc:759-799).
        if is_self_painting_layer {
            let info = self.PaintInfo(PaintPhase::kSelfOutlineOnly);
            self.ForEachFragment(DisplayItemIdType::kLayerChunk, |object| {
                if object.paints_outline() {
                    self.Painters().Box().PaintBoxFragment(object, &info);
                }
            });
        }
        if paints_children {
            result.Include(self.PaintChildren(
                self.paint_layer.expect("painting children requires a PaintLayer"),
                PaintLayerIteration::kNormalFlowAndPositiveZOrderChildren,
            ));
        }

        // Source: paint_layer_painter.cc:506-512. Controls that paint as
        // overlay (ShouldOverflowControlsPaintAsOverlay: overlay controls and
        // the root layer's classic scrollbars) are above normal-flow and
        // positive-z descendants unless StackingNode moved them after the
        // highest contained stacked descendant.
        if should_paint_content
            && fragment.paint.PaintLayerShouldOverflowControlsPaintAsOverlay()
            && !self.NeedsReorderOverlayOverflowControls()
        {
            self.PaintWithPhaseForAllFragments(
                PaintPhase::kOverlayOverflowControls,
                DisplayItemIdType::kLayerChunk,
            );
        }

        // PaintLayerPainter::Paint's mask phase: PaintFragmentWithPhase(kMask)
        // records in the Mask child's property state.
        if should_paint_content && object.applies_mask() {
            let info = self.PaintInfo(PaintPhase::kMask);
            self.ForEachFragment(DisplayItemIdType::kLayerChunk, |object| {
                self.Painters().Box().PaintBoxFragment(object, &info);
            });
        }
        result.Include(self.previous_paint_result.get());
        self.SetPreviousPaintResult(result);
        if let Some(recorder) = &subsequence_recorder {
            recorder.SetPaintResult(result);
        }
        result
    }

    /// PaintLayerPainter::PaintWithPhase (paint_layer_painter.cc:752-786):
    /// `phase` over each of the layer's fragments.
    fn PaintWithPhaseForAllFragments(
        &self,
        phase: PaintPhase,
        item_type: crate::display_item_id::DisplayItemIdType,
    ) {
        let info = self.PaintInfo(phase);
        self.ForEachFragment(item_type, |object| self.PaintWithPhase(object, &info));
    }

    // Source: paint_layer_painter.cc:790-810. Each phase paints every
    // fragment before the next phase starts.
    fn PaintForegroundPhases(&self, object: PaintObject<'_, 'static>) {
        let kLayerChunkForeground =
            crate::display_item_id::DisplayItemIdType::kLayerChunkForeground;
        self.PaintWithPhaseForAllFragments(
            PaintPhase::kDescendantBlockBackgroundsOnly,
            kLayerChunkForeground,
        );
        if object
            .Fragment()
            .expect("painted layer has a fragment")
            .paint
            .InForcedColorsMode()
        {
            self.PaintWithPhaseForAllFragments(
                PaintPhase::kForcedColorsModeBackplate,
                kLayerChunkForeground,
            );
        }
        if self.NeedsPaintPhaseFloat() {
            self.PaintWithPhaseForAllFragments(PaintPhase::kFloat, kLayerChunkForeground);
        }
        self.PaintWithPhaseForAllFragments(PaintPhase::kForeground, kLayerChunkForeground);
        if self.NeedsPaintPhaseDescendantOutlines() {
            self.PaintWithPhaseForAllFragments(
                PaintPhase::kDescendantOutlinesOnly,
                kLayerChunkForeground,
            );
        }
    }

    /// BoxFragmentPainter::Paint of one object in one phase, then its
    /// children (box_fragment_painter.cc PaintObject -> PaintBlockChildren /
    /// PaintInlineItems): the fragment cursor's children in paint order,
    /// skipping those that paint as their own layer, then the embedded child
    /// LocalFrameView (EmbeddedContentPainter). Each child is built from its
    /// cursor, FragmentData and a walk context carrying this object's
    /// contents cull rect.
    fn PaintWithPhase<'x, 'p>(&self, object: PaintObject<'x, 'static>, paint_info: &PaintInfo<'p, 'o>) {
        let mut dispatched_info = *paint_info;
        dispatched_info.svg_resource_painter = Some(PaintSvgResourceSubtree);
        let paint_info = &dispatched_info;
        let fragment = object.Fragment().expect("native Paint owner");
        // BoxFragmentPainter::PaintObject / PaintFloatingChildren
        // (box_fragment_painter.cc:904-939,1251-1290). The float phase
        // follows only paths to floats. Atomic children paint their own.
        if paint_info.phase == PaintPhase::kFloat
            && fragment.ResidentBoxFragment().is_some_and(|physical| {
                !physical.HasFloatingDescendantsForPaint()
            })
        {
            return;
        }
        if fragment.paint.IsSVGHiddenContainer()
            && !paint_info.IsSvgResourceRoot(fragment.paint.DisplayItemClientId())
        {
            return;
        }
        let mut transformed_context = paint_info.GetSvgContextPaints().map(|paints| {
            let mut result = *paints;
            ConcatOwnTransformSlots(object, &mut result.transform);
            result
        });
        if let Some(source) = object.SourceCursor().filter(|source| source.IsSvgUse()) {
            let rect = source
                .SvgContextReferenceBox()
                .expect("native SVG use geometry");
            transformed_context = Some(paint_painter_base::svg_context_paints::SvgContextPaints::New(
                object.Style(),
                fragment,
                PaintRect {
                    x: rect.x() as f64,
                    y: rect.y() as f64,
                    width: rect.width() as f64,
                    height: rect.height() as f64,
                },
                paint_info.GetSvgContextPaints(),
                Default::default(),
            ));
        }
        let paint_info = if let Some(paints) = &transformed_context {
            dispatched_info.WithSvgContextPaints(paints)
        } else {
            dispatched_info
        };
        let paint_info = &paint_info;
        self.context.borrow_mut().walk_metrics.phase_visits += 1;
        if fragment.ViewHidden() {
            self.context.borrow_mut().walk_metrics.skipped_hidden += 1;
            return;
        }
        if !fragment.ViewCanPaintFragmentOccurrence() {
            self.context.borrow_mut().walk_metrics.skipped_phase += 1;
            return;
        }
        let phase = paint_info.phase;
        // The SVG painter gates below all key on the source node kind; read
        // it once for this visit, as BoxFragmentPainter / the SVG painters
        // read their LayoutObject's type once per Paint call.
        let source_kind = fragment.paint.SourceKind();
        let painters = self.Painters();
        let svg = painters.SVG();
        let svg_scope = svg.filter(|p| p.OwnsPaintScopeForKind(object, source_kind));
        if let Some(p) = svg_scope {
            if phase != PaintPhase::kForeground {
                self.context.borrow_mut().walk_metrics.skipped_phase += 1;
                return;
            }
            if !p.ShouldPaintForKind(object, source_kind, paint_info) {
                return;
            }
        }
        let is_svg_container = svg.is_some_and(|p| p.IsContainerKind(source_kind));
        if let Some(p) = svg {
            if is_svg_container && !p.ShouldPaintContainerSubtree(object) {
                return;
            }
            if source_kind == layout::values::NodeKind::kSvgRoot && !p.ShouldPaintRootSubtree(object, paint_info) {
                return;
            }
        }
        // BoxFragmentPainter::PaintInternal owns child traversal in Chromium.
        // Rechrom keeps traversal in paint_walk, so mirror its ShouldPaint gate
        // here as well as at the recording entry; a culled box must suppress
        // the complete subtree, not merely its own display items.
        // SVGContainerPainter is the source owner for SVG container culling.
        // Its LayoutSVGModelObject visual rect is independent of the anonymous
        // zero-sized NG box fragment, so applying BoxFragmentPainter's CSS-box
        // filtered-ink cull afterwards would discard the admitted SVG subtree.
        // Chromium: svg_container_painter.cc:36-90 versus
        // box_fragment_painter.cc:615-641.
        if !is_svg_container && !painters.Box().ShouldPaintBoxFragment(object, paint_info) {
            return;
        }
        // The recording entry below repeats ShouldPaint only when this gate
        // did not already answer it for the same object and PaintInfo.
        let admitted = !is_svg_container;
        let _text_paint_timing = paint_painter_base::paint_context::ScopedTextPaintAggregation::new(
            self.context,
            object,
            phase == PaintPhase::kForeground && !paint_info.IsRenderingResourceSubtree(),
        );
        let enter_node = !self.IsLayerObject(object) || paint_info.IsRenderingResourceSubtree();
        if !enter_node
            && matches!(
                phase,
                PaintPhase::kForeground | PaintPhase::kForcedColorsModeBackplate
            )
        {
            PaintGatedFragment(object, paint_info, admitted);
        }
        if enter_node {
            PaintGatedFragment(object, paint_info, admitted);
        }

        // The caret of a text-combine box paints unscaled, in its parent's
        // property state (text_combine_parent).
        let is_text_combine = fragment.paint.IsTextCombine();
        let unscaled_text_combine_caret = phase == PaintPhase::kForeground
            && is_text_combine
            && OwnsTransformSlot(object)
            && self.context.borrow().caret.is_some();
        if unscaled_text_combine_caret {
            let _parent_properties =
                paint_artifact::ScopedPaintChunkProperties::text_combine_parent(
                    self.context,
                    object,
                    phase,
                );
            painters.Box().PaintBoxFragmentBeforeChildren(object, paint_info);
        } else {
            painters.Box().PaintBoxFragmentBeforeChildren(object, paint_info);
        }

        // The children BoxFragmentPainter::PaintObject traverses: none while
        // the LayoutObject's child paint is blocked by a display lock
        // (PaintInfo::DescendantPaintingBlocked). The embedded child frame is
        // EmbeddedContentPainter's, painted after them.
        // The children are the fragment cursor's, in fragment order
        // (PhysicalBoxFragment::Children() / the FragmentItems), read lazily.
        let blocked = fragment.paint.ChildPaintBlockedByDisplayLock();
        // Blink box_fragment_painter.cc:1100-1152. Only the selected
        // sheet paints its decorations. Document layers are traversed
        // independently with the page content transform and clip.
        let mut children = object
            .SourceCursor()
            .filter(|_| !blocked)
            .into_iter()
            .flat_map(|cursor| cursor.Children());
        let mut page_boxes = Vec::new();
        if fragment.IsPageContainer() {
            // Border and margin boxes with equal z-index keep source order.
            page_boxes.extend(children.by_ref());
            page_boxes.sort_by_key(|child| child.PaintData().Style().unwrap().ZIndex());
        }
        let page = fragment.IsPaginatedRoot().then(|| self.context.borrow().page_index);
        let mut children = children
            .skip(page.unwrap_or(0))
            .take(if page.is_some() { 1 } else { usize::MAX })
            .chain(page_boxes)
            .peekable();
        let frame_root = self
            .frames
            .and_then(|frames| frames.LocalFrameRoot(fragment.paint.DisplayItemClientId()));
        let has_children = children.peek().is_some() || frame_root.is_some();

        let needs_reference_filter_chunk = phase == PaintPhase::kForeground
            && svg.is_some_and(|p| {
                (is_svg_container && p.ContainerNeedsReferenceFilterChunk(object))
                    || p.NeedsReferenceFilterChunkForKind(object, source_kind, paint_info)
            });
        // BoxFragmentPainter::PaintObject enters ScopedBoxContentsPaintState
        // only for a box with children or items to traverse
        // (box_fragment_painter.cc:858-959, `!Children().empty() ||
        // HasItems()`); a leaf records nothing in the contents space. The
        // reference-filter chunk below still belongs to the contents state.
        let contents_paint_state = (has_children || needs_reference_filter_chunk).then(|| {
            paint_painter_base::scoped_paint_state::ScopedBoxContentsPaintState::new(paint_info, object)
        });
        if needs_reference_filter_chunk {
            self.context.borrow_mut().EnsureChunk();
        }
        // Chromium's child/item traversal consumes the PaintInfo owned by
        // ScopedBoxContentsPaintState, not the border-box input PaintInfo. Keep
        // the adjusted contents CullRect alive across the child walk.
        let contents_paint_info = contents_paint_state
            .as_ref()
            .map_or(*paint_info, |state| *state.GetPaintInfo());
        // The children's SVG context paints also cross this object's
        // ReplacedContentTransform (an SVG root's viewBox mapping).
        let contents_context = contents_paint_info
            .GetSvgContextPaints()
            .and_then(|paints| ContentsSvgContextPaints(object, paints));
        let contents_paint_info = match &contents_context {
            Some(paints) => contents_paint_info.WithSvgContextPaints(paints),
            None => contents_paint_info,
        };
        // Chromium's PaintLineBoxes visits no ordinary line in the
        // block-background phases; only a block-in-inline line paints its
        // block background there (box_fragment_painter.cc:1050-1065,
        // PaintBoxDecorationBackgroundForBlockInInline). Atomic inlines in a
        // line paint all their phases from the foreground pass (PaintBoxItem
        // -> PaintFragment -> PaintAllPhasesAtomically,
        // box_fragment_painter.cc:615-641, 2034-2077), and inline boxes paint
        // their decorations in the foreground phase only.
        let skips_ordinary_lines =
            paint_artifact::paint_phase::ShouldPaintDescendantBlockBackgrounds(phase);
        // MathML operators suppress their inline children; read once per
        // visit, on the first fragment-item child.
        let mut suppresses_fragment_items: Option<bool> = None;
        // Every child paints with this object's contents cull rect, the
        // PaintInfo cull rect ScopedBoxContentsPaintState installed above.
        let child_cull_rect = if has_children { object.cull_rect() } else { None };

        for child in children {
            let child_object =
                ResolvedFragment::new(child).Object(PaintWalkContext::new(child_cull_rect, None));
            // `!box_fragment_.HasSelfPaintingLayer()`: a child painting as its
            // own layer is painted by its PaintLayerPainter, except inside an
            // SVG resource subtree, which paints it atomically in place.
            if child_object.is_paint_layer() {
                if contents_paint_info.IsRenderingResourceSubtree() {
                    self.PaintAllPhasesAtomically(child_object, &contents_paint_info);
                }
                continue;
            }
            let child_fragment = child_object.Fragment().expect("painted child has a fragment");
            if skips_ordinary_lines && child_fragment.ViewIsLineOutsideBlockInInline() {
                continue;
            }
            // One read per child of its fragment-item type, shared by the
            // MathML operator test (ShouldPaintChildFragment) and the cull.
            // BoxFragmentPainter::PaintTextItem (box_fragment_painter.cc:
            // 2001-2024) filters the phase before mapping the ink overflow.
            let kind = child_fragment.ViewKind();
            let is_text = matches!(kind, FragmentKind::kText | FragmentKind::kGeneratedText);
            if is_text
                && !matches!(
                    phase,
                    PaintPhase::kForeground
                        | PaintPhase::kSelectionDragImage
                        | PaintPhase::kTextClip
                        | PaintPhase::kMask
                )
            {
                continue;
            }
            let child_is_fragment_item =
                is_text || kind == FragmentKind::kLine || child_fragment.ViewIsInlineBox();
            if child_is_fragment_item
                && *suppresses_fragment_items.get_or_insert_with(|| {
                    painters.Box().SuppressesFragmentItemChildren(object)
                })
            {
                continue;
            }
            // Chromium's early child cull here belongs to FragmentItems. A
            // physical child may establish its own PaintOffsetTranslation;
            // its recursive ShouldPaintFragment maps the cull rect into that
            // property space before testing its ink overflow.
            if child_is_fragment_item
                && !painters.Box().ChildIntersectsCullRect(child_object, &contents_paint_info)
            {
                continue;
            }
            // PhysicalFragment::IsPaintedAtomically of the box (atomic
            // inlines, flex/grid items, floats), read live as
            // BoxFragmentPainter::PaintFragment / Paint read it
            // (box_fragment_painter.cc:636-651).
            let is_atomic = child_fragment.ViewPaintedAtomically();
            let child_is_float = child_object.is_floating();
            match crate::phase::ClassifyChildPhase(phase, child_is_float, is_atomic) {
                crate::phase::ChildPhaseAction::Skip => {}
                crate::phase::ChildPhaseAction::PaintAtomically => {
                    let mut atomic_info = contents_paint_info.ForDescendants();
                    if child_is_float {
                        atomic_info.phase = crate::phase::FloatPaintPhase(atomic_info.phase);
                    }
                    self.PaintAllPhasesAtomically(child_object, &atomic_info);
                }
                crate::phase::ChildPhaseAction::Recurse(child_phase) => {
                    let mut child_info = contents_paint_info.ForDescendants();
                    child_info.phase = child_phase;
                    self.PaintWithPhase(child_object, &child_info);
                }
            }
        }
        if let Some((frame_root, cross_origin_to_parent)) = frame_root {
            // EmbeddedContentPainter::PaintReplaced -> LocalFrameView::Paint
            // -> FramePainter::Paint: the child's entire PaintLayer tree
            // paints at the replaced foreground position using this same
            // PaintController/GraphicsContext. Properties already carry the
            // frame location, so no bitmap or extra offset is applied.
            if phase == PaintPhase::kForeground
                && !blocked
                && fragment.Style().is_some_and(|style| {
                    style.Visibility() == style_values::EVisibility::kVisible
                })
                && !(paint_info.GetPaintFlags() & PaintFlag::kPrivacyPreserving != 0
                    && cross_origin_to_parent)
            {
                let fonts = frame_root.DocumentResources().map(|r| r.fonts.clone());
                let previous = self.context.borrow_mut().ExchangeFrameFonts(fonts);
                Self::new(frame_root, self.context, self.frames, paint_info.GetPaintFlags())
                    .Paint();
                self.context.borrow_mut().ExchangeFrameFonts(previous);
            }
        }
        drop(contents_paint_state);
        painters.Box().PaintBoxFragmentAfterChildren(object, paint_info);
        // A text-combine box is no SVG object, so this never follows its
        // restored text-combine state.
        if let Some(p) = svg_scope.filter(|_| enter_node) {
            debug_assert_eq!(phase, PaintPhase::kForeground);
            p.FinishEffectsAfterContents(object, self.context);
            if is_svg_container {
                p.PaintContainerOutlineAfterEffects(object, self.context);
            } else {
                p.PaintModelObjectOutline(object, self.context);
            }
        }
    }

    // Source: core/paint/box_fragment_painter.cc:1805-1836.
    fn PaintAllPhasesAtomically<'x, 'p>(
        &self,
        object: PaintObject<'x, 'static>,
        paint_info: &PaintInfo<'p, 'o>,
    ) {
        if matches!(
            paint_info.phase,
            PaintPhase::kSelectionDragImage | PaintPhase::kTextClip
        ) {
            self.PaintWithPhase(object, paint_info);
            return;
        }
        if paint_info.phase != PaintPhase::kForeground {
            return;
        }
        let mut local_info = *paint_info;
        for phase in crate::phase::ATOMIC_PHASES {
            // Atomic boxes paint in their owning layer's foreground. Use
            // that layer's phase requirements here too (paint_layer_painter.cc:
            // 790-810, paint_invalidator.cc:35-52), keeping the atomic order.
            // A resource subtree has no enclosing layer's phase guarantees.
            if !paint_info.IsRenderingResourceSubtree() {
                let needed = match phase {
                    PaintPhase::kForcedColorsModeBackplate => {
                        object.Fragment().expect("atomic fragment").paint.InForcedColorsMode()
                    }
                    PaintPhase::kFloat => self.NeedsPaintPhaseFloat(),
                    PaintPhase::kOutline => {
                        self.NeedsPaintPhaseDescendantOutlines() || object.paints_outline()
                    }
                    _ => true,
                };
                if !needed {
                    continue;
                }
            }
            local_info.phase = phase;
            self.PaintWithPhase(object, &local_info);
        }
    }

    // Source: core/paint/paint_layer_painter.cc:692-698. This enters the
    // reparented scroller's normal layer chunk state but records only its
    // overlay overflow-control phase.
    fn PaintOverlayOverflowControls(&self) {
        let object = self.LayerObject();
        let fragment = object.Fragment().expect("painted layer has a fragment");
        let _effectively_invisible = PaintedOutputInvisible(fragment).then(|| {
            paint_artifact::ScopedEffectivelyInvisible::new(self.context)
        });
        let _layer_chunk_properties = paint_artifact::ScopedPaintChunkProperties::layer(
            self.context,
            object,
            crate::display_item_id::DisplayItemIdType::kLayerChunk,
        );
        self.PaintWithPhaseForAllFragments(
            PaintPhase::kOverlayOverflowControls,
            crate::display_item_id::DisplayItemIdType::kLayerChunk,
        );
    }

    /// Source: paint_layer_painter.cc:623-690 (PaintChildren). `root` is this
    /// painter's PaintLayer, or a child PaintLayer without a fragment painting
    /// as a layer whose children this painter paints in its place (see
    /// PaintLayerWithoutOccurrence).
    fn PaintChildren(&self, root: &'a PaintLayer, children_to_visit: PaintLayerIteration) -> PaintResult {
        let mut result = PaintResult::kFullyPainted;
        let mut iterator = PaintLayerPaintOrderIterator::new(root, children_to_visit);
        while let Some(child) = iterator.Next() {
            // A normal-flow child outside every z-order list paints nothing:
            // no visible content, self-painting descendant or view-transition
            // name (PaintLayer::IsZOrderListVisible, paint_layer.cc:573-575).
            if !child.GetLayoutObject().IsStacked() && !child.IsZOrderListVisible() {
                continue;
            }
            // PaintLayerPainter(*child).Paint(), over the child's own
            // FragmentData list.
            result.Include(match self.ChildPainter(child) {
                Some(painter) if painter.LayerObject().is_paint_layer() => painter.Paint(),
                _ => self.PaintLayerWithoutOccurrence(child),
            });

            // Source: paint_layer_painter.cc:671-685. A target can carry more
            // than one scroller's controls, in collection order.
            if let Some(scrollers) = iterator.LayersPaintingOverlayOverflowControlsAfter(child) {
                for scroller in scrollers.iter() {
                    // Members of the live stacking node's map.
                    let scroller = unsafe { &*scroller.Get() };
                    debug_assert!(scroller.NeedsReorderOverlayOverflowControls());
                    if let Some(painter) = self.ChildPainter(scroller) {
                        painter.PaintOverlayOverflowControls();
                        // The scroller's own Paint ran earlier in this list
                        // and wrote its PaintLayer::PreviousPaintResult.
                        result.Include(scroller.PreviousPaintResult());
                    }
                }
            }
        }
        result
    }

    /// PaintLayerPainter(*layer).Paint() for a PaintLayer whose fragment does
    /// not paint as a layer: a non-self-painting layer, or an inline-level
    /// layer whose content Rechrom paints with its line box. Such a layer
    /// records no content of its own here, so Paint reduces to its early
    /// returns and its two PaintChildren calls
    /// (paint_layer_painter.cc:304-308,481-483,499-501,640-650), painted from
    /// this painter.
    fn PaintLayerWithoutOccurrence(&self, layer: &'a PaintLayer) -> PaintResult {
        if !layer.HasSelfPaintingLayerDescendant()
            || layer.GetLayoutObject().ChildPaintBlockedByDisplayLock()
        {
            return PaintResult::kFullyPainted;
        }
        let result = self.PaintChildren(layer, PaintLayerIteration::kAllChildren);
        if self.paint_flags & PaintFlag::kOmitCompositingInfo == 0 {
            layer.SetPreviousPaintResult(result);
        }
        result
    }
}

// Source SVGObjectPainter::PaintResourceSubtree (cc:93-102) and explicit
// SVGContainerPainter(marker) dispatch (svg_shape_painter.cc:282-323): the
// resource LayoutObject's subtree, reached through Layout, painted with the
// resource PaintInfo.
fn PaintSvgResourceSubtree(object: PaintObject<'_, 'static>, info: &PaintInfo<'_, '_>) {
    let cursor = object
        .SourceCursor()
        .expect("SVG resource subtree root has a resident fragment");
    let painter = LayerWalk::new(cursor, info.context, None, info.GetPaintFlags());
    painter.PaintWithPhase(painter.LayerObject(), info);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use paint_input_types::{FragmentPaintRect, PaintResources};
    use paint_input_types::layout_input::{Offset, Size};
    use paint_artifact::geometry_mapper::TranslationTransform;
    use paint_artifact::{DisplayItem, PaintRecording};
    use std::sync::Arc;

    fn cull_layer(
        self_visual_rect: PaintRect,
        contents_visual_rect: PaintRect,
        self_cull_rect: PaintRect,
        contents_cull_rect: PaintRect,
    ) -> PaintTreeNode<'static> {
        let rect = |rect: PaintRect| FragmentPaintRect {
            offset: Offset {
                x: rect.x,
                y: rect.y,
            },
            size: Size {
                width: rect.width,
                height: rect.height,
            },
        };
        let mut fragment = FragmentPaintData::default();
        fragment.paint.is_layout_box = true;
        fragment.paint.paint_layer_first_fragment_visual_rect = Some(rect(self_visual_rect));
        fragment.paint.paint_layer_contents_visual_rect = Some(rect(contents_visual_rect));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.self_cull_rect = Some(self_cull_rect);
        node.cull_rect = Some(contents_cull_rect);
        node
    }

    #[test]
    fn cull_admission_matches_self_and_contents_containment() {
        let contained = cull_layer(
            PaintRect {
                x: 10.0,
                y: 10.0,
                width: 20.0,
                height: 20.0,
            },
            PaintRect {
                x: 15.0,
                y: 15.0,
                width: 10.0,
                height: 10.0,
            },
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
        );
        assert_eq!(
            CullAdmission(PaintObject::Fixture(&contained), true, false),
            (PaintResult::kFullyPainted, true, false)
        );

        let clipped = cull_layer(
            PaintRect {
                x: 10.0,
                y: 10.0,
                width: 20.0,
                height: 20.0,
            },
            PaintRect {
                x: 15.0,
                y: 15.0,
                width: 100.0,
                height: 10.0,
            },
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 100.0,
            },
        );
        assert_eq!(
            CullAdmission(PaintObject::Fixture(&clipped), true, false),
            (PaintResult::kMayBeClippedByCullRect, true, false)
        );
    }

    #[test]
    fn cull_admission_compares_local_property_space_rectangles() {
        let local_visual_rect = PaintRect {
            x: 0.0,
            y: 3.0,
            width: 100.0,
            height: 20.0,
        };
        let local_cull_rect = PaintRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 52.0,
        };
        let mut layer = cull_layer(
            local_visual_rect,
            local_visual_rect,
            local_cull_rect,
            local_cull_rect,
        );

        // The property translation owns the integral offset, leaving a zero
        // residual FragmentData paint offset. The cull and resulting visual
        // rectangles therefore remain in this local property space.
        let translated = |parent: Arc<TransformPaintPropertyNode>, id| {
            Arc::new({
                let mut transform = (*parent).clone();
                transform.lifecycle = Default::default();
                transform.id = id;
                transform.state_mut().parent = Some(parent.clone());
                transform.state_mut().matrix = TranslationTransform(0.0, 52.0);
                transform
            })
        };
        layer.properties.nodes.transform =
            translated(layer.properties.nodes.transform.clone(), 101);
        layer.contents_properties.nodes.transform =
            translated(layer.contents_properties.nodes.transform.clone(), 102);

        assert_eq!(
            CullAdmission(PaintObject::Fixture(&layer), true, false),
            (PaintResult::kFullyPainted, true, false)
        );
    }

    #[test]
    fn cull_admission_applies_current_fragment_paint_offset() {
        let local_visual_rect = PaintRect {
            x: 0.0,
            y: 3.0,
            width: 100.0,
            height: 20.0,
        };
        let property_space_cull = PaintRect {
            x: 0.0,
            y: 52.0,
            width: 320.0,
            height: 52.0,
        };
        let mut layer = cull_layer(
            local_visual_rect,
            local_visual_rect,
            property_space_cull,
            property_space_cull,
        );
        layer.paint_offset = Offset { x: 0.0, y: 52.25 };

        assert_eq!(
            CullAdmission(PaintObject::Fixture(&layer), true, false),
            (PaintResult::kFullyPainted, true, false)
        );
    }

    #[test]
    fn known_padding_clip_returns_before_paint_when_both_rects_are_outside() {
        let layer = cull_layer(
            PaintRect {
                x: 100.0,
                y: 100.0,
                width: 20.0,
                height: 20.0,
            },
            PaintRect {
                x: 100.0,
                y: 100.0,
                width: 20.0,
                height: 20.0,
            },
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
        );
        assert_eq!(
            CullAdmission(PaintObject::Fixture(&layer), true, true),
            (PaintResult::kMayBeClippedByCullRect, false, true)
        );
    }

    #[test]
    fn ancestor_position_visibility_hides_the_layer() {
        assert!(HiddenForPositionVisibility(true, false, true));
        assert!(!HiddenForPositionVisibility(true, false, false));
        assert!(HiddenForPositionVisibility(true, true, false));
    }

    #[test]
    fn layout_dirty_and_fragmentless_layers_follow_source_early_returns() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.needs_layout = true;
        assert!(ShouldSkipForLayout(&fragment));

        fragment.paint.child_layout_blocked_by_display_lock = true;
        assert!(!ShouldSkipForLayout(&fragment));

        fragment.paint.needs_layout = false;
        fragment.paint.is_fragment_less_box = true;
        assert!(ShouldSkipForLayout(&fragment));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn subsequence_admission_requires_source_support() {
        let mut fragment = FragmentPaintData::default();
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let supports_subsequence_caching = true;
        let mut output = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        context.borrow_mut().update_chunk_id_and_properties(
            PaintObject::Fixture(&node),
            crate::display_item_id::DisplayItemIdType::kLayerChunk,
        );
        context.borrow_mut().EnsureChunk();

        assert!(ShouldCreateSubsequence(
            PaintObject::Fixture(&node),
            None,
            supports_subsequence_caching,
            &context,
            PaintFlag::kNoFlag
        ));
        context.borrow_mut().BeginSkippingCache();
        assert!(!ShouldCreateSubsequence(
            PaintObject::Fixture(&node),
            None,
            supports_subsequence_caching,
            &context,
            PaintFlag::kNoFlag
        ));
        context.borrow_mut().EndSkippingCache();
        let supports_subsequence_caching = false;
        assert!(!ShouldCreateSubsequence(
            PaintObject::Fixture(&node),
            None,
            supports_subsequence_caching,
            &context,
            PaintFlag::kNoFlag
        ));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn subsequence_admission_separates_transparent_hit_test_content() {
        let mut fragment = FragmentPaintData::default();
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let supports_subsequence_caching = true;
        let mut output = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        context.borrow_mut().update_chunk_id_and_properties(
            PaintObject::Fixture(&node),
            crate::display_item_id::DisplayItemIdType::kLayerChunk,
        );
        context.borrow_mut().EnsureChunk();

        assert!(ShouldCreateSubsequence(
            PaintObject::Fixture(&node),
            None,
            supports_subsequence_caching,
            &context,
            PaintFlag::kNoFlag
        ));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn subsequence_admission_separates_sparse_merged_bounds() {
        let mut fragment = FragmentPaintData::default();
        fragment.resources = Some(std::sync::Arc::new(PaintResources::default()));
        let mut sparse_visual_rect = FragmentPaintRect::default();
        sparse_visual_rect.offset.x = 20.0;
        sparse_visual_rect.size.width = 10.0;
        sparse_visual_rect.size.height = 10.0;
        fragment.paint.paint_layer_first_fragment_visual_rect = Some(sparse_visual_rect);
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let supports_subsequence_caching = true;
        let mut output = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        context.borrow_mut().update_chunk_id_and_properties(
            PaintObject::Fixture(&node),
            crate::display_item_id::DisplayItemIdType::kLayerChunk,
        );
        context.borrow_mut().Append(
            DisplayItem {
                rect: PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                },
                ..Default::default()
            },
            PaintObject::Fixture(&node),
        );

        assert!(!ShouldCreateSubsequence(
            PaintObject::Fixture(&node),
            None,
            supports_subsequence_caching,
            &context,
            PaintFlag::kNoFlag
        ));
        node.FixtureFragmentMut()
            .paint
            .paint_layer_first_fragment_visual_rect
            .as_mut()
            .unwrap()
            .offset
            .x = 2000.0;
        assert!(ShouldCreateSubsequence(
            PaintObject::Fixture(&node),
            None,
            supports_subsequence_caching,
            &context,
            PaintFlag::kNoFlag
        ));
    }
}

