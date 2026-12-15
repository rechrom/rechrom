//! Production point-query bridge over canonical resident Layout/Paint cursors.
//!
//! This is the single moved production implementation previously assembled in
//! the facade. It owns coordinate mapping, contour gates, hit order and
//! read-only control/text-position queries; it retains no document or geometry
//! snapshot. DOM contributes only live admission/document-element facts.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source hit ranges: core/paint/box_fragment_painter.cc:2261-2468,2487-3018;
//! core/paint/paint_layer.cc:1277-1661,1909-2042. The complete source-shaped
//! translations remain in core/paint/; this existing retained-cursor bridge
//! preserves current production behavior while their remaining typed inputs
//! are assembled. Moving it is not a claim of full source hit-test parity.
//! The legacy nearest-text query below also preserves its existing contract;
//! replacing it with complete native PositionForPoint is separate work.

use super::{ResidentCursorGeometry, ResidentCursorGeometryError};
use crate::core::layout::hit_test_location::HitTestLocation;
use foundation::{ Persistent, PhysicalOffset, PhysicalRect, PhysicalSize};
use layout::{values::OverflowControlHit, object::Scrollbar};
use ::layout::values::DocumentSelectionPosition;
use ::layout::result::{FragmentPaintData, PaintFragmentCursor};
use ::layout::object::{LayoutBox, LayoutObject};
use ::layout::values::{NodeKind, Offset};
use layout_geometry::geometry::physical_rect::PhysicalRectExt;
use paint_shape::path_hit_test::PaintPathHitTestFactory;
use std::cell::Cell;

// The two live DOM facts this point-query contract reads from the frame's
// Document (Node::isConnected, Document::documentElement).
fn ContainsNode(document: &dom::Document, node_id: u64) -> bool {
    document.FindNodeById(node_id).is_some()
}

fn DocumentElementNodeId(document: &dom::Document) -> Option<u64> {
    document
        .DocumentElement()
        .map(|element| document.Node(element).Id())
}

// ComputedStyle::UsedTransformBox(TransformBoxContext::kLayoutBox)
// (core/style/computed_style.cc): a CSS layout box resolves fill-box to
// content-box and stroke-box/view-box to border-box, so only those two
// reference boxes reach a box's transform.
fn UsedLayoutTransformBox(
    style: &layout_style::style::computed_style::ComputedStyle,
) -> paint_input_types::paint_input::PaintTransformReferenceBox {
    use paint_input_types::paint_input::PaintTransformReferenceBox;
    match style.UsedTransformBox(layout_style::style::style_transform::TransformBoxContext::kLayoutBox)
    {
        style_values::ETransformBox::kContentBox => PaintTransformReferenceBox::kContentBox,
        _ => PaintTransformReferenceBox::kBorderBox,
    }
}

#[derive(Clone, Copy)]
pub struct ResidentFragmentSource<'a> {
    cursor: PaintFragmentCursor<'a>,
    paths: &'a dyn PaintPathHitTestFactory,
}

impl<'a> ResidentFragmentSource<'a> {
    pub fn new(cursor: PaintFragmentCursor<'a>, paths: &'a dyn PaintPathHitTestFactory) -> Self {
        Self { cursor, paths }
    }
    pub fn Children(self) -> Vec<Self> {
        self.cursor
            .Children()
            .into_iter()
            .map(|cursor| Self::new(cursor, self.paths))
            .collect()
    }

    pub fn Cursor(self) -> PaintFragmentCursor<'a> {
        self.cursor
    }
}

impl std::ops::Deref for ResidentFragmentSource<'_> {
    type Target = FragmentPaintData;

    fn deref(&self) -> &Self::Target {
        &self.cursor
    }
}

// Native input is expressed in CSS viewport pixels. Fragment geometry is in
// LocalFrame::LayoutZoomFactor coordinates, matching Blink's
// LocalFrameView::ViewportToFrame conversion before hit testing.
fn LayoutPoint(fragments: ResidentFragmentSource<'_>, point: Offset) -> Offset {
    let zoom = fragments
        .cursor
        .DocumentResources()
        .map_or(1.0, |resources| resources.layout_zoom_factor)
        .max(f64::MIN_POSITIVE);
    Offset {
        x: point.x * zoom,
        y: point.y * zoom,
    }
}

// Map a root-space point through the exact same transform and scroll state as paint.
fn LocalPoint(
    fragment: &FragmentPaintData,
    // The fragment's offset in its paint-tree parent
    // (PaintFragmentCursor::ViewOffsetInContainer).
    link_offset: Offset,
    point: Offset,
    parent: Offset,
) -> Option<(Offset, Offset)> {
    let absolute = Offset {
        x: parent.x + link_offset.x,
        y: parent.y + link_offset.y,
    };
    let mut point = point;
    // Match ResolveFragmentGeometry's local paint-property order. Only the
    // paint-state owner contributes these transforms; text/line fragments can
    // borrow its style without establishing another transform node.
    if fragment.ViewEstablishesPaintState() && fragment.paint.HasSource() {
        // LayoutBoxModelObject::StickyPositionOffset() of the live sticky
        // box; zero for any other object.
        if let Some(object) = fragment.GetLayoutObject() {
            let sticky_offset = object.StickyPaintOffset();
            point.x -= sticky_offset.x;
            point.y -= sticky_offset.y;
        }
    }
    // The transform comes from the fragment's live ComputedStyle
    // (PhysicalFragment::Style()), as PaintPropertyTreeBuilder reads it
    // (ComputedStyle::Transform(), GetTransformOrigin(), UsedTransformBox()).
    let transform_style = (fragment.ViewEstablishesPaintState() && fragment.paint.HasSource())
        .then(|| fragment.Style())
        .flatten()
        .and_then(|style| {
            layout_style_paint::style_paint_values::Transform(style)
                .map(|transform| (style, transform))
        });
    if let Some((style, transform)) = transform_style {
        let reference_rect = paint_artifact::geometry_mapper::ResolveTransformReferenceRect(
            UsedLayoutTransformBox(style),
            fragment.ViewSize(),
            fragment.Borders(),
            fragment.Padding(),
        );
        // A style with transform operations always has a transform origin
        // (ComputedStyle::ApplyTransform, computed_style.cc).
        let origin = layout_style_paint::style_paint_values::TransformOrigin(style);
        let matrix = paint_artifact::geometry_mapper::ResolveTransformAroundReferenceBox(
            &transform,
            absolute,
            reference_rect,
            Some(&origin),
        );
        point = paint_artifact::geometry_mapper::MapPointWithTransform(point, &matrix, true)?;
    }
    if fragment.ViewEstablishesPaintState() {
        if let Some(transform) = fragment
            .GetLayoutObject()
            .and_then(LayoutObject::PaintSvgShape)
            .and_then(|shape| shape.local_transform.as_ref())
        {
            point = paint_artifact::geometry_mapper::MapPointWithTransform(point, transform, true)?;
        }
    }
    Some((point, absolute))
}
fn ChildOrigin(fragment: &FragmentPaintData, absolute: Offset) -> Offset {
    if fragment.ViewEstablishesPaintState() {
        Offset {
            x: absolute.x - fragment.ViewScrolledContentOffset().x,
            y: absolute.y - fragment.ViewScrolledContentOffset().y,
        }
    } else {
        absolute
    }
}

/// Reject an entire query when canonical geometry cannot be constructed;
/// never publish a tentative hit from an incomplete traversal.
struct PointQuery<'a> {
    geometry: ResidentCursorGeometry<'a>,
    error: Cell<Option<ResidentCursorGeometryError>>,
}
impl<'a> PointQuery<'a> {
    fn new(paths: &'a dyn PaintPathHitTestFactory) -> Self {
        Self {
            geometry: ResidentCursorGeometry { paths },
            error: Cell::new(None),
        }
    }
    fn result<T>(&self, value: T) -> Result<T, ResidentCursorGeometryError> {
        match self.error.get() {
            Some(error) => Err(error),
            None => Ok(value),
        }
    }
    // Source: box_fragment_painter.cc:2298-2314,2337-2349,3000-3009.
    // All shape construction borrows the resident compiled ComputedStyle and
    // delegates to canonical ContouredBorderGeometry/BorderShapePainter.
    fn border_contains(
        &self,
        fragment: &ResidentFragmentSource<'_>,
        size: ::layout::values::Size,
        point: Offset,
        absolute: Offset,
        inner: bool,
        include_fragment_sides: bool,
        allow_border_shape: bool,
    ) -> bool {
        let cursor = fragment.Cursor();
        let style = match cursor.Cursor() {
            ::layout::result::FragmentCursor::Physical { fragment, .. } => {
                fragment.Style()
            }
            ::layout::result::FragmentCursor::Inline { item, .. } => item.Style(),
        };
        let mut rect = PhysicalRect::new(
            PhysicalOffset::new(
                foundation::LayoutUnit::from_f64(absolute.x),
                foundation::LayoutUnit::from_f64(absolute.y),
            ),
            PhysicalSize::new(
                foundation::LayoutUnit::from_f64(size.width),
                foundation::LayoutUnit::from_f64(size.height),
            ),
        );
        let location =
            HitTestLocation::FromPointF(gfx::PointF::new(point.x as f32, point.y as f32));
        if allow_border_shape && style.HasBorderShape() {
            if inner {
                // Source: only the descendant border-shape clip receives the
                // LayoutBox owner's overflow-clip-margin outsets.
                if let Some(outsets) = cursor.OverflowClipMarginBorderOutsets() {
                    rect.Expand(&outsets);
                }
            }
            return match self.geometry.BorderShapeOuterPath(cursor, rect) {
                Ok(path) => location.IntersectsPath(path.as_ref()),
                Err(error) => {
                    if self.error.get().is_none() {
                        self.error.set(Some(error));
                    }
                    false
                }
            };
        }
        !style.HasBorderRadius()
            || location.IntersectsContouredRect(
                self.geometry
                    .ContouredBorder(cursor, rect, inner, include_fragment_sides)
                    .as_ref(),
            )
    }
}

fn ContouredBorderContainsAt(
    query: &PointQuery<'_>,
    fragment: &ResidentFragmentSource<'_>,
    size: ::layout::values::Size,
    point: Offset,
    absolute: Offset,
    include_fragment_sides: bool,
) -> bool {
    query.border_contains(
        fragment,
        size,
        point,
        absolute,
        false,
        include_fragment_sides,
        false,
    )
}

fn OuterBorderContains(
    query: &PointQuery<'_>,
    fragment: &ResidentFragmentSource<'_>,
    point: Offset,
    absolute: Offset,
) -> bool {
    query.border_contains(fragment, fragment.ViewSize(), point, absolute, false, true, true)
}

fn InnerBorderContains(
    query: &PointQuery<'_>,
    fragment: &ResidentFragmentSource<'_>,
    point: Offset,
    absolute: Offset,
) -> bool {
    query.border_contains(fragment, fragment.ViewSize(), point, absolute, true, false, true)
}

// Chromium: core/paint/box_fragment_painter.cc:2535-2547. A line item uses
// the containing box's style for both contoured-border checks. The first
// check places the containing box geometry at the line item's self-ink origin;
// the second resolves the same style against the line bounds themselves.
fn LineSelfBordersContain(
    query: &PointQuery<'_>,
    fragment: &ResidentFragmentSource<'_>,
    containing_box: Option<&ResidentFragmentSource<'_>>,
    point: Offset,
    absolute: Offset,
) -> bool {
    if fragment.ViewKind() != ::layout::result::FragmentKind::kLine {
        return true;
    }
    let Some(containing_box) = containing_box else {
        return true;
    };
    // FragmentItem::SelfInkOverflowRect() of the line item, read live.
    let overflow_origin = fragment
        .Cursor()
        .SelfInkOverflowRect()
        .map_or(absolute, |overflow| Offset {
            x: absolute.x + overflow.offset.left.ToDouble(),
            y: absolute.y + overflow.offset.top.ToDouble(),
        });
    ContouredBorderContainsAt(
        query,
        containing_box,
        containing_box.ViewSize(),
        point,
        overflow_origin,
        true,
    ) && ContouredBorderContainsAt(query, containing_box, fragment.ViewSize(), point, absolute, false)
}

fn HitGeometry(
    query: &PointQuery<'_>,
    fragment: &ResidentFragmentSource<'_>,
    point: Offset,
    parent: Offset,
) -> Option<(Offset, Offset, bool, bool)> {
    // Chromium: core/paint/box_fragment_painter.cc:2261-2271. The same
    // canonical fragmentation policy gates both paint and NodeAtPoint; a
    // repeated non-first monolithic fragment cannot contribute descendants or
    // become a hit target through this package's flattened traversal.
    if fragment.ViewHidden()
        || fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer)
        || !fragment.ViewCanPaintFragmentOccurrence()
    {
        return None;
    }
    let (point, absolute) =
        LocalPoint(fragment, fragment.Cursor().ViewOffsetInContainer(), point, parent)?;
    if fragment.ViewKind() == ::layout::result::FragmentKind::kLine {
        // The line item's FragmentItem::InkOverflowRect(), read live.
        if let Some(overflow) = fragment.Cursor().InkOverflowRect() {
            let left = absolute.x + overflow.offset.left.ToDouble();
            let top = absolute.y + overflow.offset.top.ToDouble();
            if point.x < left
                || point.y < top
                || point.x >= left + overflow.size.width.ToDouble()
                || point.y >= top + overflow.size.height.ToDouble()
            {
                return None;
            }
        }
        if !OuterBorderContains(query, fragment, point, absolute) {
            return None;
        }
    }
    let hit_bounds = fragment.ViewTextHitTestBounds().unwrap_or(
        ::layout::result::FragmentPaintRect {
            offset: Offset::default(),
            size: fragment.ViewSize(),
        },
    );
    let hit_left = absolute.x + hit_bounds.offset.x;
    let hit_top = absolute.y + hit_bounds.offset.y;
    let inside = point.x >= hit_left
        && point.y >= hit_top
        && point.x < hit_left + hit_bounds.size.width
        && point.y < hit_top + hit_bounds.size.height;
    let outside_overflow_clip = fragment.ViewHitTestOverflowClip().is_some_and(|clip| {
        let left = absolute.x + clip.offset.x;
        let top = absolute.y + clip.offset.y;
        point.x < left
            || point.y < top
            || point.x >= left + clip.size.width
            || point.y >= top + clip.size.height
    });
    if !inside && outside_overflow_clip {
        return None;
    }
    // BoxFragmentPainter::NodeAtPoint: rectangular overflow, display lock and
    // the inner contoured border suppress descendants, not the box's own hit.
    let children_clipped = fragment.GetLayoutObject().is_some_and(LayoutObject::ChildPaintBlockedByDisplayLock)
        || outside_overflow_clip
        || (fragment.ViewHitTestOverflowClip().is_some()
            && !InnerBorderContains(query, fragment, point, absolute));
    Some((point, absolute, inside, children_clipped))
}

fn OverflowControlAt(
    fragment: ResidentFragmentSource<'_>,
    point: Offset,
    absolute: Offset,
) -> OverflowControlHit {
    let Some(area) = fragment.Cursor().ScrollableArea() else {
        return OverflowControlHit::None;
    };
    // The source owning area decides which control was hit and returns that
    // exact native owner. Do not reconstruct it from painted axis rectangles.
    area.HitTestOverflowControls(&foundation::ToRoundedPoint(
        &foundation::PhysicalOffset::new(
            foundation::LayoutUnit::from_f64(point.x - absolute.x),
            foundation::LayoutUnit::from_f64(point.y - absolute.y),
        ),
    ))
}

/// A query result borrows the exact resident hit owner, never a copied tree.
#[derive(Clone)]
pub struct ResidentHitTarget<'a> {
    pub node_id: u64,
    pub fragment: PaintFragmentCursor<'a>,
    pub local_point: Offset,
    pub overflow_controls: bool,
    /// HitTestResult::GetScrollbar()->GetLayoutBox() == LayoutView.  Keep the
    /// source owner classification from the same resident hit instead of
    /// performing a second fragment walk in Interaction.
    pub frame_view_scrollbar: bool,
    pub native_scrollbar: Option<Persistent<Scrollbar>>,
}
type CursorHit<'a> = ResidentHitTarget<'a>;

fn ScrollbarHitTarget<'f>(
    document: &dom::Document,
    fragment: ResidentFragmentSource<'f>,
    point: Offset,
    absolute: Offset,
) -> Option<CursorHit<'f>> {
    // LayoutObject::VisibleToHitTestRequest over the box's live style
    // (layout_object.h; ComputedStyle::VisibleToHitTesting).
    if !(fragment.Cursor().Style().VisibleToHitTesting()
        && ContainsNode(document, fragment.ViewNodeId()))
    {
        return None;
    }
    let native_scrollbar = match OverflowControlAt(fragment, point, absolute) {
        OverflowControlHit::None => return None,
        OverflowControlHit::Scrollbar(owner) => Some(Persistent::from_ptr(owner)),
        OverflowControlHit::Corner | OverflowControlHit::Resizer => None,
    };
    // LayoutView::UpdateHitTestResult (layout_view.cc): a hit on the view's
    // own scrollbar has no inner node of its own, so the result names the
    // document element; the LayoutView's node is the Document.
    let is_view = fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView);
    let node_id = if is_view {
        DocumentElementNodeId(document).unwrap_or_else(|| fragment.ViewNodeId())
    } else {
        fragment.ViewNodeId()
    };
    Some(CursorHit {
        node_id,
        fragment: fragment.Cursor(),
        local_point: Offset {
            x: point.x - absolute.x,
            y: point.y - absolute.y,
        },
        overflow_controls: true,
        frame_view_scrollbar: native_scrollbar.is_some() && fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView),
        native_scrollbar,
    })
}

// Chromium: core/paint/box_fragment_painter.cc:2352-2361. Table rows and
// sections participate in descendant hit testing, but are not ordinary event
// targets themselves. Visual-overflow/occlusion testing is a separate request
// kind and does not enter this event-targeting path.
fn CanHitTestSelf(fragment: &FragmentPaintData) -> bool {
    if fragment.ViewKind() == ::layout::result::FragmentKind::kLine
        && matches!(fragment.paint.SourceKind(), NodeKind::kSvgText)
    {
        return false;
    }
    if matches!(fragment.paint.SourceKind(), NodeKind::kSvgText) {
        // LayoutSVGText hit testing: `style.UsedPointerEvents() ==
        // EPointerEvents::kBoundingBox` on the fragment's live style.
        return fragment.Style().is_some_and(|style| {
            style.UsedPointerEvents() == style_values::EPointerEvents::kBoundingBox
        });
    }
    !fragment.GetLayoutObject().is_some_and(|object| {
        matches!(
            object.StyleRef().Display(),
            style_values::EDisplay::kTableRow
                | style_values::EDisplay::kTableRowGroup
                | style_values::EDisplay::kTableHeaderGroup
                | style_values::EDisplay::kTableFooterGroup
        )
    })
}

// Chromium: core/paint/box_fragment_painter.cc:2427-2444. LayoutView has no
// DOM node of its own. When its box is the hit, use the document element only
// when that element is represented by a direct physical child fragment.
fn ViewHitTarget<'f>(
    document: &dom::Document,
    fragment: ResidentFragmentSource<'f>,
) -> Option<ResidentFragmentSource<'f>> {
    if !fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView) {
        return None;
    }
    let element_id = DocumentElementNodeId(document)?;
    fragment
        .Children()
        .into_iter()
        .find(|child| child.ViewNodeId() == element_id)
}

fn SelfHitTarget<'f>(
    query: &PointQuery<'_>,
    document: &dom::Document,
    fragment: ResidentFragmentSource<'f>,
    containing_box: Option<&ResidentFragmentSource<'f>>,
    inside: bool,
    point: Offset,
    absolute: Offset,
) -> Option<CursorHit<'f>> {
    if !inside
        || !CanHitTestSelf(&fragment)
        // Chromium: VisibleToHitTestRequest over the fragment's Style()
        // (box_fragment_painter.cc:2352-2361; ComputedStyle::
        // VisibleToHitTesting, computed_style.h:2007-2010).
        || !fragment.Cursor().Style().VisibleToHitTesting()
        || !LineSelfBordersContain(query, &fragment, containing_box, point, absolute)
        || !OuterBorderContains(query, &fragment, point, absolute)
    {
        return None;
    }
    if let Some(child) = ViewHitTarget(document, fragment) {
        // LayoutView::UpdateHitTestResult (layout_view.cc): the point in the
        // document element's box, `point - layout_box->PhysicalLocation()`
        // plus the view's scrolled content offset.
        let origin = ChildOrigin(&fragment, absolute);
        return Some(CursorHit {
            node_id: child.ViewNodeId(),
            fragment: child.Cursor(),
            local_point: Offset {
                x: point.x - origin.x - child.Cursor().ViewOffsetInContainer().x,
                y: point.y - origin.y - child.Cursor().ViewOffsetInContainer().y,
            },
            overflow_controls: false,
            frame_view_scrollbar: false,
            native_scrollbar: None,
        });
    }
    ContainsNode(document, fragment.ViewNodeId()).then(|| CursorHit {
        node_id: fragment.ViewNodeId(),
        fragment: fragment.Cursor(),
        local_point: Offset {
            x: point.x - absolute.x,
            y: point.y - absolute.y,
        },
        overflow_controls: false,
        frame_view_scrollbar: false,
        native_scrollbar: None,
    })
}

#[derive(Clone, Copy)]
struct HitLayer<'a> {
    fragment: ResidentFragmentSource<'a>,
    point: Offset,
    parent: Offset,
    classification: paint::queries::PaintLayerClassification,
}

fn ChildrenAreFlexOrGridItems(fragment: &FragmentPaintData) -> bool {
    fragment.paint.HasSource()
        && fragment.GetLayoutObject().is_some_and(|object| {
            matches!(
                object.StyleRef().Display(),
                style_values::EDisplay::kFlex
                    | style_values::EDisplay::kWebkitBox
                    | style_values::EDisplay::kGrid
                    | style_values::EDisplay::kGridLanes
                    | style_values::EDisplay::kInlineGridLanes
            )
        })
}

/// `To<LayoutBox>(object).IsFixedToView()`, read from the live LayoutBox as
/// PrePaint's fixed-position context switch reads it
/// (paint_property_tree_builder.cc); hit testing follows the same context.
fn IsFixedToView(fragment: &FragmentPaintData) -> bool {
    fragment.GetLayoutObject().is_some_and(|object| {
        unsafe { foundation::DynamicTo::<LayoutBox>(object).as_ref() }
            .is_some_and(|layout_box| layout_box.IsFixedToView(std::ptr::null()))
    })
}

// PaintLayerPainter flattens non-stacking layers into their nearest stacking
// context and stable-sorts the result by Chromium's three paint-order groups.
// Preserve the physical
// geometry path with each candidate so hit testing can walk that order in
// reverse without teaching interaction how paint layers are classified.
fn CollectHitLayers<'a>(
    query: &PointQuery<'_>,
    fragment: ResidentFragmentSource<'a>,
    point: Offset,
    parent: Offset,
    root_point: Offset,
    output: &mut Vec<HitLayer<'a>>,
) {
    let Some((point, absolute, _, children_clipped)) = HitGeometry(query, &fragment, point, parent)
    else {
        return;
    };
    if children_clipped {
        return;
    }
    let children_are_flex_or_grid_items = ChildrenAreFlexOrGridItems(&fragment);
    for child in fragment.Children() {
        let (child_point, child_parent) = if IsFixedToView(&child) {
            (root_point, Offset::default())
        } else {
            (point, ChildOrigin(&fragment, absolute))
        };
        let classification = paint::queries::ClassifyFragmentPaintLayer(
            &child,
            false,
            children_are_flex_or_grid_items,
        );
        if classification.is_paint_layer {
            output.push(HitLayer {
                fragment: child,
                point: child_point,
                parent: child_parent,
                classification,
            });
            if !classification.is_stacking_context {
                CollectHitLayers(query, child, child_point, child_parent, root_point, output);
            }
        } else {
            CollectHitLayers(query, child, child_point, child_parent, root_point, output);
        }
    }
}

// Chromium: core/paint/box_fragment_painter.cc:2446-2468,2586-2629,
// 2671-2774,2801-2998. The native code exposes four HitTestPhase calls;
// interaction has one point-event API, so it consumes the same phase order
// internally while the resident tree replaces InlineCursor overloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EventHitPhase {
    Foreground,
    Float,
    BlockBackground,
}

fn IsSvgHitObject(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::kSvgGroup
            | NodeKind::kSvgHiddenContainer
            | NodeKind::kSvgResourceClipper
            | NodeKind::kSvgResourceMasker
            | NodeKind::kSvgForeignObject
            | NodeKind::kSvgText
            | NodeKind::kSvgInline
            | NodeKind::kSvgTSpan
            | NodeKind::kSvgTextPath
            | NodeKind::kSvgShape
            | NodeKind::kSvgImage
            | NodeKind::kSvgViewportContainer
    )
}

fn SelfHitPhase(fragment: &FragmentPaintData) -> EventHitPhase {
    if matches!(
        fragment.ViewKind(),
        ::layout::result::FragmentKind::kText
            | ::layout::result::FragmentKind::kGeneratedText
            | ::layout::result::FragmentKind::kLine
    ) || fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutInline)
        || fragment.ViewIsInlineBox()
        || fragment.ViewIsReplaced()
        || IsSvgHitObject(fragment.paint.SourceKind())
    {
        EventHitPhase::Foreground
    } else {
        EventHitPhase::BlockBackground
    }
}

fn HitTestNormalFlowPhase<'f>(
    query: &PointQuery<'_>,
    document: &dom::Document,
    fragment: ResidentFragmentSource<'f>,
    point: Offset,
    parent: Offset,
    root_point: Offset,
    include_self: bool,
    phase: EventHitPhase,
    containing_box: Option<&ResidentFragmentSource<'f>>,
) -> Option<CursorHit<'f>> {
    let (point, absolute, inside, children_clipped) = HitGeometry(query, &fragment, point, parent)?;
    // Overflow controls are painted after this subtree. Give their owner the
    // same frontmost hit priority, especially for overlay scrollbars which
    // otherwise dispatch through to covered links and controls.
    if phase == EventHitPhase::Foreground {
        if let Some(target) = ScrollbarHitTarget(document, fragment, point, absolute) {
            return Some(target);
        }
    }
    let children_are_flex_or_grid_items = ChildrenAreFlexOrGridItems(&fragment);
    if !children_clipped {
        for child in fragment.Children().into_iter().rev() {
            if paint::queries::ClassifyFragmentPaintLayer(
                &child,
                false,
                children_are_flex_or_grid_items,
            )
            .is_paint_layer
            {
                continue;
            }
            let child_is_float =
                child.GetLayoutObject().is_some_and(|object| object.StyleRef().IsFloating());
            let child_is_atomic = child.ViewPaintedAtomically();
            let (child_point, child_parent) = if IsFixedToView(&child) {
                (root_point, Offset::default())
            } else {
                (point, ChildOrigin(&fragment, absolute))
            };
            let target = match phase {
                EventHitPhase::Foreground if child_is_float => None,
                EventHitPhase::Foreground if child_is_atomic => HitTestNormalFlow(
                    query,
                    document,
                    child,
                    child_point,
                    child_parent,
                    root_point,
                    true,
                    Some(&fragment),
                ),
                EventHitPhase::Foreground => HitTestNormalFlowPhase(
                    query,
                    document,
                    child,
                    child_point,
                    child_parent,
                    root_point,
                    true,
                    phase,
                    Some(&fragment),
                ),
                EventHitPhase::Float if child_is_float => HitTestNormalFlow(
                    query,
                    document,
                    child,
                    child_point,
                    child_parent,
                    root_point,
                    true,
                    Some(&fragment),
                ),
                EventHitPhase::Float if !child_is_atomic => HitTestNormalFlowPhase(
                    query,
                    document,
                    child,
                    child_point,
                    child_parent,
                    root_point,
                    true,
                    phase,
                    Some(&fragment),
                ),
                EventHitPhase::BlockBackground if !child_is_float && !child_is_atomic => {
                    HitTestNormalFlowPhase(
                        query,
                        document,
                        child,
                        child_point,
                        child_parent,
                        root_point,
                        true,
                        phase,
                        Some(&fragment),
                    )
                }
                _ => None,
            };
            if target.is_some() {
                return target;
            }
        }
    }
    (include_self && SelfHitPhase(&fragment) == phase)
        .then(|| {
            SelfHitTarget(
                query,
                document,
                fragment,
                containing_box,
                inside,
                point,
                absolute,
            )
        })
        .flatten()
}

fn HitTestNormalFlow<'f>(
    query: &PointQuery<'_>,
    document: &dom::Document,
    fragment: ResidentFragmentSource<'f>,
    point: Offset,
    parent: Offset,
    root_point: Offset,
    include_self: bool,
    containing_box: Option<&ResidentFragmentSource<'f>>,
) -> Option<CursorHit<'f>> {
    for phase in [
        EventHitPhase::Foreground,
        EventHitPhase::Float,
        EventHitPhase::BlockBackground,
    ] {
        if let Some(target) = HitTestNormalFlowPhase(
            query,
            document,
            fragment,
            point,
            parent,
            root_point,
            include_self,
            phase,
            containing_box,
        ) {
            return Some(target);
        }
    }
    None
}

fn HitTestPaintLayer<'f>(
    query: &PointQuery<'_>,
    document: &dom::Document,
    layer: &HitLayer<'f>,
    root_point: Offset,
) -> Option<CursorHit<'f>> {
    if layer.classification.is_stacking_context {
        HitTestStackingContext(
            query,
            document,
            layer.fragment,
            layer.point,
            layer.parent,
            root_point,
        )
    } else {
        HitTestNormalFlow(
            query,
            document,
            layer.fragment,
            layer.point,
            layer.parent,
            root_point,
            true,
            None,
        )
    }
}

fn HitTestStackingContext<'f>(
    query: &PointQuery<'_>,
    document: &dom::Document,
    fragment: ResidentFragmentSource<'f>,
    point: Offset,
    parent: Offset,
    root_point: Offset,
) -> Option<CursorHit<'f>> {
    let (local_point, absolute, inside, _) = HitGeometry(query, &fragment, point, parent)?;
    if let Some(target) = ScrollbarHitTarget(document, fragment, local_point, absolute) {
        return Some(target);
    }
    let mut layers = Vec::new();
    CollectHitLayers(query, fragment, point, parent, root_point, &mut layers);
    // Stable sorting preserves physical order inside normal flow and for equal
    // z-index, matching PaintLayerPaintOrderIterator. Hit testing consumes the
    // positive-stacked group first, then normal flow, then negative stacked.
    layers.sort_by_key(|layer| {
        let c = layer.classification;
        if layer.fragment.GetLayoutObject().is_some_and(LayoutObject::IsOverscrollAreaParent) {
            (3, 0)
        } else if !c.is_stacked {
            (1, 0)
        } else if c.stacking_level < 0 {
            (0, c.stacking_level)
        } else {
            (2, c.stacking_level)
        }
    });
    let negative_count = layers.partition_point(|layer| {
        layer.classification.is_stacked && layer.classification.stacking_level < 0
    });
    let normal_count =
        layers[negative_count..].partition_point(|layer| !layer.classification.is_stacked);
    let positive_start = negative_count + normal_count;
    let overscroll_start =
        layers.partition_point(|layer| !layer.fragment.GetLayoutObject().is_some_and(LayoutObject::IsOverscrollAreaParent));
    // Paint appends overscroll-area parents in reverse chaining order, so the
    // inverse hit-test walk consumes this stored group forward.
    for layer in &layers[overscroll_start..] {
        if let Some(target) = HitTestPaintLayer(query, document, layer, root_point) {
            return Some(target);
        }
    }
    for layer in layers[positive_start..overscroll_start].iter().rev() {
        if let Some(target) = HitTestPaintLayer(query, document, layer, root_point) {
            return Some(target);
        }
    }
    for layer in layers[negative_count..positive_start].iter().rev() {
        if let Some(target) = HitTestPaintLayer(query, document, layer, root_point) {
            return Some(target);
        }
    }
    if let Some(target) = HitTestNormalFlow(
        query, document, fragment, point, parent, root_point, false, None,
    ) {
        return Some(target);
    }
    for layer in layers[..negative_count].iter().rev() {
        if let Some(target) = HitTestPaintLayer(query, document, layer, root_point) {
            return Some(target);
        }
    }
    SelfHitTarget(
        query,
        document,
        fragment,
        None,
        inside,
        local_point,
        absolute,
    )
}

pub fn HitTest<'f>(
    document: &dom::Document,
    fragment: impl Into<ResidentFragmentSource<'f>>,
    point: Offset,
) -> Result<Option<ResidentHitTarget<'f>>, ResidentCursorGeometryError> {
    let fragment = fragment.into();
    let point = LayoutPoint(fragment, point);
    let query = PointQuery::new(fragment.paths);
    query.result(HitTestStackingContext(
        &query,
        document,
        fragment,
        point,
        Offset::default(),
        point,
    ))
}
/// `layout` resolves the chosen node's document tree order through
/// LayoutNode::LogicalTreeOrder instead of a copied fragment-slot value.
pub fn TextPositionAtPoint<'a>(
    layout: ::layout::result::LayoutOutput<'_>,
    fragment: impl Into<ResidentFragmentSource<'a>>,
    point: Offset,
    require_inside: bool,
) -> Result<Option<DocumentSelectionPosition>, ResidentCursorGeometryError> {
    fn visit(
        query: &PointQuery<'_>,
        fragment: ResidentFragmentSource<'_>,
        point: Offset,
        parent: Offset,
        root_point: Offset,
        require_inside: bool,
        best: &mut Option<(f64, f64, DocumentSelectionPosition)>,
    ) {
        let Some((point, absolute, inside, children_clipped)) =
            HitGeometry(query, &fragment, point, parent)
        else {
            return;
        };
        if matches!(
            fragment.ViewKind(),
            ::layout::result::FragmentKind::kText
                | ::layout::result::FragmentKind::kGeneratedText
        ) && fragment.paint.TextControlHost().is_none()
            && {
                // The text's live style: visibility and UsedUserSelect()
                // (computed_style.h:1836-1841), as PositionForPoint skips
                // user-select:none text.
                let style = fragment.Cursor().Style();
                style.Visibility() == style_values::EVisibility::kVisible
                    && style.UsedUserSelect() != style_values::EUserSelect::kNone
            }
            && (!require_inside || inside)
        {
            let dy = (absolute.y - point.y)
                .max(0.0)
                .max(point.y - absolute.y - fragment.ViewSize().height);
            let local = Offset {
                x: point.x - absolute.x,
                y: point.y - absolute.y,
            };
            if let Some(offset) = fragment.Cursor().TextOffsetForPoint(local) {
                let x = fragment
                    .Cursor()
                    .TextInlinePosition(offset)
                    .unwrap_or(local.x);
                let dx = (absolute.x + x - point.x).abs();
                let candidate = DocumentSelectionPosition {
                    // Resolved once for the chosen position below.
                    tree_order: 0,
                    node_id: fragment.ViewNodeId(),
                    offset,
                };
                if best
                    .as_ref()
                    .is_none_or(|(old_dy, old_dx, _)| (dy, dx) < (*old_dy, *old_dx))
                {
                    *best = Some((dy, dx, candidate));
                }
            }
        }
        if children_clipped {
            return;
        }
        for child in fragment.Children().into_iter().rev() {
            let (child_point, child_parent) = if IsFixedToView(&child) {
                (root_point, Offset::default())
            } else {
                (point, ChildOrigin(&fragment, absolute))
            };
            visit(
                query,
                child,
                child_point,
                child_parent,
                root_point,
                require_inside,
                best,
            );
        }
    }

    let fragment = fragment.into();
    let point = LayoutPoint(fragment, point);
    let mut best = None;
    let query = PointQuery::new(fragment.paths);
    visit(
        &query,
        fragment,
        point,
        Offset::default(),
        point,
        require_inside,
        &mut best,
    );
    query.result(best.map(|(_, _, mut position)| {
        // Chromium orders selection endpoints by DOM tree position
        // (Position::CompareTo); read the same resident document-order index
        // fragment selection paint compares against. Anonymous (generated)
        // text has no node and keeps order 0.
        position.tree_order = (position.node_id != 0)
            .then(|| layout.Node(position.node_id))
            .flatten()
            .and_then(|node| node.LogicalTreeOrder())
            .unwrap_or(0);
        position
    }))
}
