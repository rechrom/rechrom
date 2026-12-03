//! Call-scoped projections of Layout's resident PhysicalFragment/FragmentItems.
//!
//! No fragment directory, geometry snapshot, or child vector is constructed.
//! Source traversal remains in BoxFragmentPainter. Values returned by its
//! ports carry only the borrowed source cursor and the same query services.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Borrowed operations project physical_fragment.h:298-308,363,384-407,549-569;
//! physical_box_fragment.h:353-366,402-423; fragment_item.h:196-223,263-280,
//! 496-509; and inline_cursor.h:676-706. Traversal branches stay in the
//! translated core/paint/box_fragment_painter.rs source owner.
//!
//! This required-services adapter is the production Page hit-test route.
//! Source layer traversal, DOM result owners and virtual geometry operations
//! are supplied by the call-scoped resident binding below.
use ::layout::fragment::ResidentBoxGeometry as _;
use crate::{
    core::{
        layout::{
            hit_test_location::HitTestLocation,
            hit_test_phase::HitTestPhase,
            hit_test_result::{HitTestResult, HitTestNode},
        },
        paint::box_fragment_painter::*,
    },
    platform::geometry::{contoured_rect::ContouredRectHitTest, path::PathHitTest},
};
use foundation::{gfx, PhysicalOffset, PhysicalRect, PhysicalSize};
use ::layout::fragment::{
    FragmentItem as NativeItem, PhysicalBoxFragment, PhysicalFragment as NativePhysicalFragment,
};
use ::layout::views::hit_test::LayoutObject;
use ::layout::output::FragmentCursor;
use ::layout::paint::PaintFragmentCursor;
/// DOM and the existing geometry owners supply their canonical query results
/// (query_services.rs); the fragment and layer projections hold them.
pub use query_services::ResidentQueryServices;

/// The resident PhysicalFragment (physical_fragment.h) BoxFragmentPainter
/// walks: the Paint cursor over the native fragment and the query services.
#[derive(Clone, Copy)]
pub struct ResidentFragment<'a> {
    /// Paint client identity. For inline child boxes this remains the
    /// FragmentItem even while `physical` supplies the linked box geometry.
    cursor: PaintFragmentCursor<'a>,
    physical: Option<&'a NativePhysicalFragment>,
    services: &'a ResidentQueryServices<'a>,
}
impl<'a> ResidentFragment<'a> {
    pub fn new(cursor: PaintFragmentCursor<'a>, services: &'a ResidentQueryServices<'a>) -> Self {
        Self {
            cursor,
            physical: None,
            services,
        }
    }
    pub fn Cursor(self) -> PaintFragmentCursor<'a> {
        self.cursor
    }
    fn Rebind(&self, cursor: PaintFragmentCursor<'a>) -> Self {
        Self::new(cursor, self.services)
    }
    fn RebindPhysical(&self, physical: &'a NativePhysicalFragment) -> Self {
        Self {
            cursor: self.cursor,
            physical: Some(physical),
            services: self.services,
        }
    }
    fn Physical(&self) -> Option<&'a NativePhysicalFragment> {
        self.physical
            .or_else(|| self.cursor.Cursor().PhysicalFragment())
    }
    fn Object(&self) -> &'a LayoutObject {
        let object = if let Some(fragment) = self.physical {
            fragment.GetSelfOrContainerLayoutObject()
        } else {
            match self.cursor.Cursor() {
                FragmentCursor::Physical { fragment, .. } => {
                    fragment.GetSelfOrContainerLayoutObject()
                }
                FragmentCursor::Inline { item, .. } => item.GetLayoutObject(),
            }
        };
        unsafe { object.as_ref() }.expect("resident layout owner")
    }
    fn Box(&self) -> Option<&'a PhysicalBoxFragment> {
        let fragment = self.Physical()?;
        fragment
            .IsBox()
            .then(|| unsafe { &*(fragment as *const _ as *const PhysicalBoxFragment) })
    }
    fn Item(&self) -> &'a NativeItem {
        self.cursor
            .Cursor()
            .InlineItem()
            .expect("positioned native fragment item")
    }
    fn ItemOwner(&self) -> Option<(&'a PhysicalBoxFragment, &'a [NativeItem])> {
        if self.physical.is_some() {
            let box_ = self.Box()?;
            return unsafe { box_.Items().as_ref() }.map(|items| (box_, items.Items()));
        }
        match self.cursor.Cursor() {
            FragmentCursor::Inline {
                container, items, ..
            } => Some((container, items.Items())),
            FragmentCursor::Physical { .. } => {
                let box_ = self.Box()?;
                unsafe { box_.Items().as_ref() }.map(|items| (box_, items.Items()))
            }
        }
    }
    fn Node(
        &self,
        node: *mut ::layout::input::Node,
    ) -> Option<HitTestNode> {
        let node = unsafe { node.as_ref() }?;
        self.services.ResolveNativeNode(node)
    }
    // The fragment's ComputedStyle (physical_fragment.h Style()); an inline
    // item cursor reads the item's style.
    pub fn Style(&self) -> &'a ComputedStyle {
        if let Some(fragment) = self.physical {
            fragment.Style()
        } else {
            match self.cursor.Cursor() {
                FragmentCursor::Physical { fragment, .. } => fragment.Style(),
                FragmentCursor::Inline { item, .. } => item.Style(),
            }
        }
    }
}

// Source: physical_fragment.h / physical_box_fragment.h, the members
// BoxFragmentPainter reads.
impl<'a> ResidentFragment<'a> {
    pub fn Flags(&self) -> FragmentFlags {
        let physical = self.Physical();
        FragmentFlags {
            can_traverse: self.Object().CanTraversePhysicalFragments(),
            first_for_node: self.Box().is_none_or(PhysicalBoxFragment::IsFirstForNode),
            can_paint_multiple_fragments: self.cursor.ViewCanPaintMultipleFragments(),
            hidden_for_paint: physical.is_some_and(|fragment| fragment.IsHiddenForPaint()),
            atomic_inline: physical.is_some_and(|f| f.IsAtomicInline()),
            self_painting_layer: physical.is_some_and(|fragment| fragment.HasSelfPaintingLayer()),
            table_part: physical.is_some_and(|f| f.IsTablePart()),
            table_row: self.Object().IsTableRow(),
            table_section: self.Object().IsTableSection(),
            svg_text: self.Object().IsSVGText(),
            opaque: physical.is_some_and(|f| f.IsOpaque()),
            inline_box: physical.is_some_and(|f| f.IsInlineBox()),
            block_in_inline: physical.is_some_and(|f| f.IsBlockInInline()),
            floating: physical.is_some_and(|f| f.IsFloating()),
            painted_atomically: physical.is_some_and(|f| f.IsPaintedAtomically()),
            floating_descendants: physical.is_some_and(|f| f.HasFloatingDescendantsForPaint()),
            destroyed_or_moved: physical.is_some_and(|f| f.IsLayoutObjectDestroyedOrMoved()),
            clip_overflow: self.cursor.ViewHitTestOverflowClip().is_some(),
            scroll_container: self.Object().IsScrollContainer(),
            non_overlay_overscroll_container: physical
                .is_some_and(|fragment| fragment.IsNonOverlayOverscrollScrollContainer()),
            non_visible_overflow: self.Object().ShouldClipOverflowAlongEitherAxis(),
            is_box: physical.is_some_and(|f| f.IsBox()),
        }
    }
    pub fn Size(&self) -> PhysicalSize {
        self.Physical()
            .map_or_else(|| self.cursor.Cursor().Size(), NativePhysicalFragment::Size)
    }
    /// The PhysicalBoxFragment HitTestResult::SetNodeAndPosition reads
    /// (hit_test_result.cc:186-195).
    pub fn ResultFragment(&self) -> Option<&'a PhysicalBoxFragment> {
        self.Box()
    }
    pub fn NodeForHitTest(&self) -> Option<HitTestNode> {
        let node = self.Physical().map_or_else(
            || self.Object().NodeForHitTest(),
            |fragment| fragment.NodeForHitTest(),
        );
        self.Node(node)
    }
    pub fn GetNode(&self) -> Option<HitTestNode> {
        let node = self
            .Physical()
            .map_or_else(|| self.Object().GetNode(), NativePhysicalFragment::GetNode);
        self.Node(node)
    }
    pub fn SelfOrContainerLayoutObject(&self) -> &'a LayoutObject {
        let object = self
            .Physical()
            .map(|fragment| fragment.GetSelfOrContainerLayoutObject())
            .unwrap_or_else(|| self.Object() as *const LayoutObject as *mut LayoutObject);
        unsafe { object.as_ref() }.expect("resident physical fragment layout owner")
    }
    pub fn Children(&self) -> FragmentChildren<'a> {
        FragmentChildren { owner: *self }
    }
    pub fn Items(&self) -> Option<InlineCursor<'a>> {
        self.ItemOwner().map(|_| InlineCursor::Root(self))
    }
    pub fn ScrolledContentOffset(&self) -> PhysicalOffset {
        offset(self.cursor.ViewScrolledContentOffset())
    }
    pub fn OverscrollContentOffset(&self) -> PhysicalOffset {
        self.Box().map_or(PhysicalOffset::default(), |box_| {
            let offset = box_.PixelSnappedOverscrollContentOffset();
            PhysicalOffset::FromPoint(&gfx::Point::new(offset.x(), offset.y()))
        })
    }
    pub fn IsInSelfHitTestingPhase(&self, phase: HitTestPhase) -> bool {
        let native_phase = match phase {
            HitTestPhase::kForeground => ::layout::views::hit_test::HitTestPhase::kForeground,
            HitTestPhase::kFloat => ::layout::views::hit_test::HitTestPhase::kFloat,
            HitTestPhase::kDescendantBlockBackgrounds => ::layout::views::hit_test::HitTestPhase::kDescendantBlockBackgrounds,
            HitTestPhase::kSelfBlockBackground => ::layout::views::hit_test::HitTestPhase::kSelfBlockBackground,
        };
        self.Physical()
            .is_some_and(|fragment| fragment.IsInSelfHitTestingPhase(native_phase))
    }
}

// Source: .h:263-340; .cc:2715-2716,2890-2891 (box_fragment_painter). The
// resident child span of a PhysicalBoxFragment, borrowed per link.
#[derive(Clone, Copy)]
pub struct FragmentChildren<'a> {
    owner: ResidentFragment<'a>,
}
impl<'a> FragmentChildren<'a> {
    pub fn len(&self) -> usize {
        self.owner.Box().map_or(0, |box_| box_.Children().len())
    }
    pub fn at(&self, index: usize) -> FragmentLink<'a> {
        let link = &self.owner.Box().expect("physical child owner").Children()[index];
        let cursor = self
            .owner
            .cursor
            .ForPhysicalFragment(unsafe { &*link.fragment.Get() });
        FragmentLink {
            fragment: self.owner.Rebind(cursor),
            offset: link.offset,
        }
    }
}
pub struct FragmentLink<'a> {
    pub fragment: ResidentFragment<'a>,
    pub offset: PhysicalOffset,
}

// Source: inline_cursor.h:676-706. The fragment owning FragmentItems; the
// cursor positions are indices into its canonical item span.
impl<'a> ResidentFragment<'a> {
    pub fn At(&self, position: usize) -> ResidentFragmentItem<'a> {
        let (container, _) = self.ItemOwner().expect("native FragmentItems owner");
        ResidentFragmentItem(self.Rebind(self.cursor.ForInlineItem(container, position)))
    }
    pub fn SiblingItemIndices(&self, parent: Option<usize>) -> Vec<usize> {
        let Some((container, items)) = self.ItemOwner() else {
            return Vec::new();
        };
        let mut cursor = ::layout::fragment::InlineCursor::from_fragment(container);
        if let Some(parent) = parent {
            cursor.MoveToFragmentItem(&items[parent]);
            cursor = cursor.CursorForDescendants();
        }
        let mut indices = ::layout::fragment::InlineBackwardCursor::new(&cursor)
            .IntoSiblingItemIndices();
        if let Some(parent) = parent {
            // Native descendant cursors root their item span at parent + 1.
            // Project positions into the unchanged canonical FragmentItems.
            for index in &mut indices {
                *index += parent + 1;
            }
        }
        indices
    }
}

/// The resident FragmentItem (fragment_item.h) at an inline cursor position.
#[derive(Clone, Copy)]
pub struct ResidentFragmentItem<'a>(ResidentFragment<'a>);
impl<'a> ResidentFragmentItem<'a> {
    /// The item at an inline Paint cursor.
    pub fn new(cursor: PaintFragmentCursor<'a>, services: &'a ResidentQueryServices<'a>) -> Self {
        Self(ResidentFragment::new(cursor, services))
    }
    pub fn Cursor(&self) -> PaintFragmentCursor<'a> {
        self.0.cursor
    }
    pub fn Flags(&self) -> ItemFlags {
        let item = self.0.Item();
        ItemFlags {
            kind: if item.IsText() {
                ItemKind::Text
            } else if item.Type() == NativeItem::kLine {
                ItemKind::Line
            } else {
                ItemKind::Box
            },
            hidden_for_paint: item.IsHiddenForPaint(),
            svg_text: item.IsSvgText(),
            // Chromium: BoxFragmentPainter::HitTestTextItem tests
            // FragmentItem::HasSvgTransformForBoundingBox() on the item.
            svg_bounding_box_transform: item.HasSvgTransformForBoundingBox(),
            svg_inline: self.0.Object().IsSVGInline(),
            self_painting_layer: item.HasSelfPaintingLayer(),
            floating: item.IsFloating(),
            inline_box: item.IsInlineBox(),
            block_in_inline: item.IsBlockInInline(),
            ellipsis: item.IsEllipsis(),
            destroyed_or_moved: item.IsLayoutObjectDestroyedOrMoved(),
        }
    }
    pub fn Style(&self) -> &'a ComputedStyle {
        self.0.Style()
    }
    pub fn NodeForHitTest(&self) -> Option<HitTestNode> {
        self.0.Node(self.0.Item().NodeForHitTest())
    }
    pub fn LayoutObject(&self) -> &'a LayoutObject {
        self.0.Object()
    }
    pub fn BoxFragment(&self) -> Option<ResidentFragment<'a>> {
        // FragmentItem remains the Paint client for an inline child box. Its
        // linked PhysicalFragment supplies geometry, but rebinding the cursor
        // to that fragment would discard the item's canonical Paint sidecar.
        let fragment = unsafe { self.0.Item().BoxFragment().as_ref() }?;
        Some(self.0.RebindPhysical(fragment))
    }
    pub fn LineBoxFragment(&self) -> Option<ResidentFragment<'a>> {
        let fragment = unsafe { self.0.Item().LineBoxFragment().as_ref() }?;
        Some(self.0.RebindPhysical(fragment))
    }
    pub fn OffsetInContainerFragment(&self) -> PhysicalOffset {
        *self.0.Item().OffsetInContainerFragment()
    }
    pub fn InkOverflowRect(&self) -> PhysicalRect {
        self.0.Item().InkOverflowRect()
    }
    pub fn SelfInkOverflowRect(&self) -> PhysicalRect {
        self.0.Item().SelfInkOverflowRect()
    }
    pub fn SvgUnscaledQuad(&self) -> gfx::QuadF {
        self.0.Item().SvgUnscaledQuad()
    }
    pub fn ObjectBoundingBox(&self) -> gfx::RectF {
        self.0
            .Item()
            .ObjectBoundingBox(unsafe { &*self.0.ItemOwner().expect("SVG FragmentItems").0.Items() })
    }
    pub fn ComputeTextBoundsRectForHitTest(
        &self,
        offset: PhysicalOffset,
        visual_overflow: bool,
    ) -> PhysicalRect {
        self.0
            .Item()
            .ComputeTextBoundsRectForHitTest(offset, visual_overflow)
    }
}
fn offset(value: ::layout::input::Offset) -> PhysicalOffset {
    PhysicalOffset::new(
        foundation::LayoutUnit::FromDoubleRound(value.x),
        foundation::LayoutUnit::FromDoubleRound(value.y),
    )
}
// Source: .cc:323-393,598-607,2280-2313,2430-2443,2492-2503,3000-3018
// (box_fragment_painter). The synchronous geometry operations the painter
// reads from the fragment's Layout and Paint owners.
impl<'a> ResidentFragment<'a> {
    pub fn MayIntersect(
        &self,
        result: &HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.services
            .MayIntersect(self.cursor, result, location, offset)
    }
    pub fn ChildPaintBlockedByDisplayLock(&self) -> bool {
        self.Object().ChildPaintBlockedByDisplayLock()
    }
    pub fn AtomicInlineItemHiddenForPaint(&self) -> bool {
        let mut cursor = ::layout::fragment::InlineCursor::default();
        cursor.MoveToLayoutObject(self.Object());
        cursor.IsNotNull() && cursor.Current().IsHiddenForPaint()
    }
    pub fn IsLayoutView(&self) -> bool {
        self.Object().IsLayoutView()
    }
    pub fn DocumentElement(&self) -> Option<HitTestNode> {
        self.services.DocumentElement()
    }
    pub fn ObjectBoundingBox(&self) -> gfx::RectF {
        self.services.ObjectBoundingBox(self.cursor)
    }
    pub fn OverflowClipRect(&self) -> PhysicalRect {
        self.Box()
            .expect("overflow clipping physical box")
            .OverflowClipRect(
                foundation::OverlayScrollbarClipBehavior::kExcludeOverlayScrollbarSizeForHitTesting,
            )
    }
    pub fn OverflowClipMarginOutsets(&self) -> Option<[foundation::LayoutUnit; 4]> {
        let box_ = self
            .Box()
            .filter(|box_| box_.ShouldApplyOverflowClipMargin())?;
        let outsets = box_.OverflowClipMarginOutsets();
        Some([outsets.top, outsets.right, outsets.bottom, outsets.left])
    }
    pub fn BorderShapeOuterPath(&self, rect: PhysicalRect) -> Box<dyn PathHitTest + 'a> {
        self.services.BorderShapeOuterPath(self.cursor, rect)
    }
    pub fn ContouredInnerBorder(&self, rect: PhysicalRect) -> Box<ContouredRectHitTest<'a>> {
        self.services.ContouredBorder(self.cursor, rect, true, true)
    }
    pub fn ContouredBorder(
        &self,
        rect: PhysicalRect,
        sides: bool,
    ) -> Box<ContouredRectHitTest<'a>> {
        self.services
            .ContouredBorder(self.cursor, rect, false, sides)
    }
    pub fn ApplyFiltersToRect(&self, rect: PhysicalRect) -> PhysicalRect {
        self.services.ApplyFiltersToRect(self.cursor, rect)
    }
    pub fn VisualOverflowRectIncludingFilters(&self) -> PhysicalRect {
        self.services
            .VisualOverflowRectIncludingFilters(self.cursor)
    }
    pub fn TextCombineBounds(
        &self,
        item: &ResidentFragmentItem<'_>,
        offset: PhysicalOffset,
    ) -> Option<PhysicalRect> {
        self.services.TextCombineBounds(self.cursor, item, offset)
    }
    pub fn HasLayer(&self) -> bool {
        self.Object().HasLayer()
    }
    pub fn ShouldPaintReplacedNormalFlowInline(&self) -> bool {
        self.services
            .ShouldPaintReplacedNormalFlowInline(self.cursor)
    }
    pub fn HitTestReplacedNormalFlowInline(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
    ) -> bool {
        self.services
            .HitTestReplacedNormalFlowInline(self.cursor, result, location)
    }
    pub fn LegacyHitTestAllPhases(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.services
            .LegacyHitTestAllPhases(self.cursor, result, location, offset)
    }
    pub fn LegacyNodeAtPoint(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        self.services
            .LegacyNodeAtPoint(self.cursor, result, location, offset, phase)
    }
    pub fn HitTestOverflowControl(
        &self,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.services
            .HitTestOverflowControl(self.cursor, result, location, offset)
    }
    pub fn HitTestCulledInline(
        &self,
        parent: &LayoutObject,
        result: &mut HitTestResult<'_, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        cursor: InlineCursor<'_>,
    ) -> bool {
        self.services
            .HitTestCulledInline(self.cursor, parent, result, location, offset, cursor)
    }
}

// Source PaintLayer projections consume the same committed owner borrowed by
// PrePaint. No layer graph, property tree or fragment geometry is duplicated.
use crate::core::paint::{paint_layer::PaintLayerIteration, paint_layer_hit_test::*};
// The committed FragmentData / ObjectPaintProperties (core/paint/
// fragment_data.h, object_paint_properties.h) PaintLayer::HitTestLayer reads
// (paint_layer.cc) are PrePaint's derived state; the Paint facade's
// PaintQuery borrows them. The property nodes are paint_artifact values.
use paint::queries::{PaintQuery, ResidentLayerSelection, ResidentPaintHitTest};
use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, PaintPropertyRole, TransformPaintPropertyNode,
};
use std::{rc::Rc, sync::Arc};
pub type ResidentLayerResult<'r> = HitTestResult<'r, ()>;

#[derive(Clone, Copy)]
pub struct ResidentLayer<'a> {
    pub paint: PaintQuery<'a>,
    pub root: PaintFragmentCursor<'a>,
    pub cursor: PaintFragmentCursor<'a>,
    pub resident: ResidentPaintHitTest<'a>,
    pub services: &'a ResidentQueryServices<'a>,
}
impl<'a> ResidentLayer<'a> {
    pub fn new(
        paint: PaintQuery<'a>,
        root: PaintFragmentCursor<'a>,
        cursor: PaintFragmentCursor<'a>,
        services: &'a ResidentQueryServices<'a>,
    ) -> Option<Self> {
        Some(Self {
            paint,
            root,
            cursor,
            resident: paint.ResidentLayerHitTest(cursor)?,
            services,
        })
    }
    fn Object(&self) -> &'a LayoutObject {
        unsafe { self.cursor.Cursor().GetLayoutObject().as_ref() }
            .expect("source layer LayoutObject")
    }
    fn Native(&self) -> &'a ::layout::views::hit_test::PaintLayer {
        self.root
            .LayerForPaintObject(
                self.resident
                    .LayoutObjectIdentity()
                    .expect("layer source identity"),
            )
            .expect("source PaintLayer")
    }
    fn ForObject(&self, object: &'a LayoutObject) -> Option<Self> {
        let cursor = self.root.ForLayoutObject(object)?;
        Self::new(self.paint, self.root, cursor, self.services)
    }
    fn ForResident(&self, resident: ResidentPaintHitTest<'a>) -> Option<Self> {
        let cursor = self.root.ForPaintObject(resident.LayoutObjectIdentity()?)?;
        Some(Self {
            cursor,
            resident,
            ..*self
        })
    }
    fn Box(&self) -> Option<&'a PhysicalBoxFragment> {
        let fragment = self.cursor.Cursor().PhysicalFragment()?;
        fragment
            .IsBox()
            .then(|| unsafe { &*(fragment as *const _ as *const PhysicalBoxFragment) })
    }
    fn FeaturesValue(&self) -> LayerHitTestFeatures {
        use foundation::RuntimeEnabledFeatures as Features;
        LayerHitTestFeatures {
            unbounded_element: Features::UnboundedElementEnabled(),
            border_radius_for_stacking_context:
                Features::HitTestBorderRadiusForStackingContextEnabled(),
            container_transform_for_preserve_3d:
                Features::HitTestContainerTransformStateForPreserve3dEnabled(),
            stacking_context_is_not_stacked: Features::StackingContextIsNotStackedEnabled(),
            replaced_normal_flow_stacking_inline_paint:
                Features::ReplacedNormalFlowStackingInlinePaintEnabled(),
            canvas_draw_element: self.Object().CanvasDrawElementEnabledForLayout(),
        }
    }
}
impl LayerFragmentData for ResidentPaintHitTest<'_> {
    fn NativeOwner(&self) -> ResidentPaintHitTest<'_> {
        *self
    }
    fn Identity(&self) -> usize {
        (*self).Identity()
    }
    fn PaintOffset(&self) -> PhysicalOffset {
        (*self).PaintOffset()
    }
    fn LocalBorderTransform(&self) -> &Arc<TransformPaintPropertyNode> {
        (*self).LocalBorderTransform()
    }
    fn ContentsTransform(&self) -> &Arc<TransformPaintPropertyNode> {
        (*self).ContentsTransform()
    }
    fn PreTransform(&self) -> &Arc<TransformPaintPropertyNode> {
        (*self).PreTransform()
    }
    fn PaintProperties(&self) -> Option<&dyn LayerPaintProperties> {
        self.HasPaintProperties()
            .then_some(self as &dyn LayerPaintProperties)
    }
}
impl LayerPaintProperties for ResidentPaintHitTest<'_> {
    fn HasCSSTransformPropertyNode(&self) -> bool {
        [
            PaintPropertyRole::Translate,
            PaintPropertyRole::Rotate,
            PaintPropertyRole::Scale,
            PaintPropertyRole::Offset,
            PaintPropertyRole::Transform,
        ]
        .into_iter()
        .any(|role| self.Transform(role).is_some())
    }
    fn Perspective(&self) -> Option<&Arc<TransformPaintPropertyNode>> {
        self.Transform(PaintPropertyRole::Perspective)
            .map(|n| n as _)
    }
    fn HasElementCanvasTransform(&self) -> bool {
        self.Transform(PaintPropertyRole::ElementCanvasTransform)
            .is_some()
    }
    fn CSSTransformPropertiesOutsideToInside(
        &self,
    ) -> Box<dyn Iterator<Item = &Arc<TransformPaintPropertyNode>> + '_> {
        Box::new(
            [
                PaintPropertyRole::Translate,
                PaintPropertyRole::Rotate,
                PaintPropertyRole::Scale,
                PaintPropertyRole::Offset,
                PaintPropertyRole::Transform,
            ]
            .into_iter()
            .filter_map(|role| {
                self.Transform(role)
                    .map(|node| node as &Arc<TransformPaintPropertyNode>)
            }),
        )
    }
    fn InnerBorderRadiusClip(&self) -> Option<&ClipPaintPropertyNode> {
        self.Clip(PaintPropertyRole::InnerBorderRadiusClip)
            .map(|clip| clip as _)
    }
}
impl<'r> LayerPhysicalFragment<ResidentLayerResult<'r>> for ResidentLayer<'_> {
    fn MayIntersect(
        &self,
        result: &ResidentLayerResult<'r>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.services
            .MayIntersect(self.cursor, result, location, offset)
    }
    fn NodeAtPoint(
        &self,
        result: &mut ResidentLayerResult<'r>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        NodeAtPointInFragment(
            &ResidentFragment::new(self.cursor, self.services),
            location,
            offset,
            phase,
            result,
        )
    }
}
impl<'r> PaintLayerHitTest<ResidentLayerResult<'r>> for ResidentLayer<'_> {
    fn Identity(&self) -> usize {
        self.resident.Identity()
    }
    fn Facts(&self) -> LayerFacts {
        let layer = self.Native();
        LayerFacts {
            root: layer.IsRootLayer(),
            self_painting: layer.IsSelfPaintingLayer(),
            self_painting_descendant: layer.HasSelfPaintingLayerDescendant(),
            invisible_for_position_visibility: layer.InvisibleForPositionVisibility(),
            ancestor_invisible_for_position_visibility: layer
                .HasAncestorInvisibleForPositionVisibility(),
            preserves_3d: layer.Preserves3D(),
            has_3d_transform: layer.Has3DTransform(),
            has_3d_descendant: layer.Has3DTransformedDescendant(),
            scrollable_area: !layer.GetLayoutObject().GetScrollableArea().is_null(),
            needs_reorder_overlay_controls: self.resident.NeedsReorderOverlayControls(),
        }
    }
    fn LayoutFacts(&self) -> LayerLayoutFacts {
        let object = self.Object();
        let (represented_by_transition_pseudo, has_view_transition_pseudo) =
            self.services.TransitionFacts(self.cursor);
        LayerLayoutFacts {
            layout_identity: object as *const _ as usize,
            can_contain_fixed: object.CanContainFixedPositionObjects(),
            can_contain_absolute: object.CanContainAbsolutePositionObjects(),
            prepaint_clean: true,
            layout_pending: object.NeedsLayout(),
            needs_layout: object.NeedsLayout(),
            child_layout_blocked: object.ChildLayoutBlockedByDisplayLock(),
            fragment_less: object.IsFragmentLessBox(),
            nonzero_effective_opacity: self.resident.HasNonZeroEffectiveOpacity(),
            stacking_context: object.IsStackingContext(),
            represented_by_transition_pseudo,
            unbounded_descendant: object.IsInclusiveDescendantOfUnboundedElement(),
            global_root_scroller: object.IsGlobalRootScroller(),
            svg_foreign_object: object.IsSVGForeignObject(),
            has_clip_path: object.HasClipPath(),
            has_border_shape: object.StyleRef().HasBorderShape(),
            clips_overflow_both_axes: object.ShouldClipOverflowAlongBothAxis(),
            backface_hidden: object.HasHiddenBackface(),
            child_paint_blocked: object.ChildPaintBlockedByDisplayLock(),
            layout_inline: object.IsLayoutInline(),
            can_traverse_fragments: object.CanTraversePhysicalFragments(),
            fragmented: object.IsFragmented(),
            floating: object.IsFloating(),
            replaced_normal_flow_stacking_context: object
                .IsReplacedNormalFlowStackingContext(object.StyleRef()),
            canvas: object.IsCanvas(),
            canvas_layout_subtree: object.InputCanvasLayoutSubtree(),
            view_transition_root: object.IsViewTransitionRoot(),
            has_view_transition_pseudo,
        }
    }
    fn Features(&self) -> LayerHitTestFeatures {
        self.FeaturesValue()
    }
    fn Parent(&self) -> Option<Box<dyn PaintLayerHitTest<ResidentLayerResult<'r>> + '_>> {
        let parent = unsafe { self.Native().Parent().as_ref() }?;
        self.ForObject(parent.GetLayoutObject())
            .map(|layer| Box::new(layer) as _)
    }
    fn NearestAncestorElementLayoutIdentity(&self) -> Option<usize> {
        let mut object = unsafe { self.Object().Parent().as_ref() };
        while let Some(current) = object {
            if unsafe { current.GetNode().as_ref() }.is_some_and(|node| node.IsElementNode()) {
                return Some(current as *const _ as usize);
            }
            object = unsafe { current.Parent().as_ref() };
        }
        None
    }
    fn FirstFragment(&self) -> Rc<dyn LayerFragmentData + '_> {
        Rc::new(self.resident)
    }
    fn FragmentData(&self) -> Box<dyn Iterator<Item = Rc<dyn LayerFragmentData + '_>> + '_> {
        Box::new(
            self.root
                .FragmentsForLayoutObject(self.Object())
                .filter_map(|cursor| {
                    self.paint
                        .ResidentHitTest(cursor)
                        .map(|resident| Rc::new(resident) as Rc<dyn LayerFragmentData>)
                }),
        )
    }
    fn PhysicalFragment(
        &self,
        index: usize,
    ) -> Option<Rc<dyn LayerPhysicalFragment<ResidentLayerResult<'r>> + '_>> {
        let object =
            ::layout::output::NativeHitTestCursor::ForObject(self.Object());
        let first = object.FirstPhysicalFragment()?;
        let box_ = unsafe { first.OwnerLayoutBox().as_ref() }?;
        if index >= box_.PhysicalFragmentCount() as usize {
            return None;
        }
        let fragment = unsafe { box_.GetPhysicalFragment(index).as_ref() }?;
        let cursor = self.root.ForPhysicalFragment(fragment);
        Some(Rc::new(Self::new(
            self.paint,
            self.root,
            cursor,
            self.services,
        )?))
    }
    fn HasLayoutBoxWithBlockFragments(&self) -> bool {
        !self.Native().GetLayoutBoxWithBlockFragments().is_null()
    }
    fn CanPaintMultipleFragments(&self) -> bool {
        self.cursor.ViewCanPaintMultipleFragments()
    }
    fn CalculateClipRects(
        &self,
        root: &dyn PaintLayerHitTest<ResidentLayerResult<'r>>,
        root_fragment: Rc<dyn LayerFragmentData + '_>,
        fragment: Rc<dyn LayerFragmentData + '_>,
        clip: OverflowClipBehavior,
    ) -> (PhysicalOffset, LayerClipRect, LayerClipRect) {
        let rects = self.paint.CalculateResidentLayerClipRects(self.root, self.resident,
            root_fragment.NativeOwner(), fragment.NativeOwner(), paint::queries::ResidentLayerClipOptions {
                same_root_layer: self.Identity() == root.Identity(), respect_root_clip: clip == OverflowClipBehavior::Respect,
                unbounded_element: self.FeaturesValue().unbounded_element,
                singular_transform_fix: foundation::RuntimeEnabledFeatures::GeometryMapperSingularTransformFixEnabled(),
                overlay_scrollbar_behavior: foundation::OverlayScrollbarClipBehavior::kExcludeOverlayScrollbarSizeForHitTesting });
        let convert = |rect: paint::queries::ResidentLayerClipRect| LayerClipRect {
            rect: rect.rect,
            has_radius: rect.has_radius,
            is_infinite: rect.is_infinite,
        };
        (
            rects.layer_offset,
            convert(rects.background),
            convert(rects.foreground),
        )
    }
    fn Projection(
        &self,
        source: &Arc<TransformPaintPropertyNode>,
        destination: &Arc<TransformPaintPropertyNode>,
    ) -> gfx::Transform {
        use paint_artifact::geometry_mapper_source::{
            geometry_mapper::GeometryMapper,
            native::{NativeGeometryMapperContext, NativeTransformNode},
        };
        GeometryMapper::<NativeGeometryMapperContext>::SourceToDestinationProjection(
            &NativeTransformNode::from_arc(source.clone()),
            &NativeTransformNode::from_arc(destination.clone()),
        )
        .as_source()
        .clone()
    }
    fn TransformIsAncestorOf(
        &self,
        ancestor: &Arc<TransformPaintPropertyNode>,
        descendant: &Arc<TransformPaintPropertyNode>,
    ) -> bool {
        // Source: TransformPaintPropertyNode::IsAncestorOf over live parents.
        let ancestor: &Arc<TransformPaintPropertyNode> = ancestor;
        let mut node = Some(descendant.clone());
        while let Some(current) = node {
            if std::sync::Arc::ptr_eq(ancestor, &current) {
                return true;
            }
            node = paint_artifact::property_cell::with_access(|a| current.Parent(a).cloned());
        }
        false
    }
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        self.services.RootFrameToVisualViewport(point)
    }
    fn HitTestOverflowControl(
        &self,
        result: &mut ResidentLayerResult<'r>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
    ) -> bool {
        self.services
            .HitTestOverflowControl(self.cursor, result, location, offset)
    }
    fn LayoutNodeAtPoint(
        &self,
        result: &mut ResidentLayerResult<'r>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool {
        self.services
            .LegacyNodeAtPoint(self.cursor, result, location, offset, phase)
    }
    fn UpdateHitTestResult(&self, result: &mut ResidentLayerResult<'r>, point: PhysicalOffset) {
        if result.InnerNode().is_none() {
            let node = unsafe { self.Object().NodeForHitTest().as_ref() }
                .and_then(|node| self.services.ResolveNativeNode(node));
            if node.is_some() {
                result.SetNodeAndPosition(node, point);
            }
        }
    }
    fn LayoutAncestorNodes(&self) -> Box<dyn Iterator<Item = Option<HitTestNode>> + '_> {
        Box::new(
            std::iter::successors(Some(self.Object()), |object| unsafe {
                object.Parent().as_ref()
            })
            .map(|object| {
                unsafe { object.NodeForHitTest().as_ref() }
                    .and_then(|node| self.services.ResolveNativeNode(node))
            }),
        )
    }
    fn EnclosingLinkEventParentOrSelf(&self, node: &HitTestNode) -> Option<dom::Element> {
        crate::core::dom::node_hit_test::EnclosingLinkEventParentOrSelf(&node.document, node.node)
    }
    fn VisualOverflowRect(&self) -> PhysicalRect {
        self.services
            .VisualOverflowRectIncludingFilters(self.cursor)
    }
    fn ReversePaintOrder(
        &self,
        children: PaintLayerIteration,
    ) -> Box<dyn Iterator<Item = Box<dyn PaintLayerHitTest<ResidentLayerResult<'r>> + '_>> + '_>
    {
        let selection = ResidentLayerSelection {
            negative_z: children.0 & 1 != 0,
            normal_flow: children.0 & 2 != 0,
            positive_z: children.0 & 4 != 0,
        };
        let order = self
            .paint
            .ReverseResidentLayerOrder(self.cursor, selection)
            .expect("prepared canonical layer order");
        Box::new(order.filter_map(|resident| {
            self.ForResident(resident)
                .map(|layer| Box::new(layer) as Box<dyn PaintLayerHitTest<ResidentLayerResult<'r>>>)
        }))
    }
    fn CanvasReversePaintOrder(
        &self,
    ) -> Box<dyn Iterator<Item = Box<dyn PaintLayerHitTest<ResidentLayerResult<'r>> + '_>> + '_>
    {
        self.ReversePaintOrder(PaintLayerIteration::kAllChildren)
    }
    fn OverlayOverflowControlsAfter(
        &self,
        child: &dyn PaintLayerHitTest<ResidentLayerResult<'r>>,
    ) -> Box<
        dyn DoubleEndedIterator<Item = Box<dyn PaintLayerHitTest<ResidentLayerResult<'r>> + '_>>
            + '_,
    > {
        let child_fragment = child.FirstFragment();
        let child_owner = child_fragment.NativeOwner();
        let source = child_owner
            .LayoutObjectIdentity()
            .and_then(|identity| self.root.ForPaintObject(identity));
        let order =
            source.and_then(|source| self.paint.ResidentOverlayControlsAfter(self.cursor, source));
        Box::new(order.into_iter().flatten().filter_map(|resident| {
            self.ForResident(resident)
                .map(|layer| Box::new(layer) as Box<dyn PaintLayerHitTest<ResidentLayerResult<'r>>>)
        }))
    }
    fn LocalOriginInAncestor(
        &self,
        ancestor: &dyn PaintLayerHitTest<ResidentLayerResult<'r>>,
    ) -> PhysicalOffset {
        let root = ancestor.FirstFragment();
        let transform = self.Projection(self.resident.PreTransform(), root.LocalBorderTransform());
        let point = transform.MapPoint(gfx::PointF::new(
            self.resident.PaintOffset().left.ToFloat(),
            self.resident.PaintOffset().top.ToFloat(),
        ));
        PhysicalOffset::FromPointFRound(&point) - root.PaintOffset()
    }
    fn ClipPathHitTest(&self, location: &HitTestLocation) -> bool {
        self.services.ClipPathHitTest(self.cursor, location)
    }
    fn HasLayoutBox(&self) -> bool {
        self.Object().IsBox()
    }
    fn BorderBoxRect(&self) -> PhysicalRect {
        ::layout::output::NativeHitTestCursor::ForObject(self.Object())
            .PhysicalBorderBoxRect()
    }
    fn ShouldApplyOverflowClipMargin(&self) -> bool {
        self.Box()
            .is_some_and(|box_| box_.ShouldApplyOverflowClipMargin())
    }
    fn ExpandByBorderOutsetsForClipping(&self, rect: &mut PhysicalRect) {
        if let Some(box_) = self.Box() {
            let outsets = box_.OverflowClipMarginOutsets();
            rect.ExpandEdges(outsets.top, outsets.right, outsets.bottom, outsets.left);
        }
    }
    fn BorderShapeOuterPath(&self, border: PhysicalRect) -> Option<Box<dyn PathHitTest + '_>> {
        self.services.BorderShapePath(self.cursor, border)
    }
    fn ContainerBorderRadiusClips(
        &self,
    ) -> Box<dyn Iterator<Item = (usize, Option<&ClipPaintPropertyNode>)> + '_> {
        Box::new(
            std::iter::successors(
                unsafe { self.Object().Container().as_ref() },
                |object| unsafe { object.Container().as_ref() },
            )
            .map(|object| {
                let clip = self
                    .root
                    .ForLayoutObject(object)
                    .and_then(|cursor| self.paint.ResidentHitTest(cursor))
                    .and_then(|resident| resident.Clip(PaintPropertyRole::InnerBorderRadiusClip))
                    ;
                (object as *const _ as usize, clip)
            }),
        )
    }
}

/// Canonical contour/path geometry for resident source hit-test ports. The
/// embedding injects its existing backend path factory; no browser algorithm,
/// geometry cache or retained fragment projection is introduced.
pub struct ResidentCursorGeometry<'a> {
    pub paths: &'a dyn paint_shape::path_hit_test::PaintPathHitTestFactory,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentCursorGeometryError {
    MissingLayoutOwner,
    InvalidBorderShape(paint_shape::basic_shape_path::InvalidBasicShape),
}
struct ResidentPath(Box<dyn paint_shape::path_hit_test::PaintPathHitTest>);
impl PathHitTest for ResidentPath {
    fn CountVerbs(&self) -> i32 {
        self.0.count_verbs()
    }
    fn Intersects(&self, quad: &gfx::QuadF) -> bool {
        self.0.intersects(quad, None)
    }
    fn Contains(&self, point: gfx::PointF) -> bool {
        self.0.contains(point, None)
    }
    fn IntersectsWithWindRule(&self, quad: &gfx::QuadF, rule: foundation::WindRule) -> bool {
        self.0.intersects(quad, Some(PathFill(rule)))
    }
    fn ContainsWithWindRule(&self, point: gfx::PointF, rule: foundation::WindRule) -> bool {
        self.0.contains(point, Some(PathFill(rule)))
    }
}
fn PathFill(rule: foundation::WindRule) -> paint_artifact::paint_clip_path::PaintPathFillType {
    match rule {
        foundation::WindRule::RULE_NONZERO => paint_artifact::paint_clip_path::PaintPathFillType::Winding,
        foundation::WindRule::RULE_EVENODD => paint_artifact::paint_clip_path::PaintPathFillType::EvenOdd,
    }
}
impl ResidentCursorGeometry<'_> {
    // Source: box_fragment_painter.cc:2297-2313,2337-2349,3000-3018;
    // ContouredBorderGeometry:contoured_border_geometry.cc:27-269.
    pub fn ContouredBorder(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
        inner: bool,
        include_fragment_sides: bool,
    ) -> Box<ContouredRectHitTest<'_>> {
        let style = match cursor.Cursor() {
            FragmentCursor::Physical { fragment, .. } => fragment.Style(),
            FragmentCursor::Inline { item, .. } => item.Style(),
        };
        let sides = if include_fragment_sides {
            cursor
                .Cursor()
                .PhysicalFragment()
                .filter(|fragment| fragment.IsBox())
                .map(|fragment| {
                    unsafe { &*(fragment as *const _ as *const PhysicalBoxFragment) }
                        .SidesToInclude()
                })
                .unwrap_or_default()
        } else {
            Default::default()
        };
        let contour = if inner {
            paint_shape::contoured_border::PixelSnappedContouredInnerBorder(style, rect, sides)
        } else {
            paint_shape::contoured_border::PixelSnappedContouredBorder(style, rect, sides)
        };
        Box::new(ContouredRectHitTest {
            contour,
            paths: self.paths,
        })
    }
    // Source: border_shape_utils.cc:13-51; border_shape_painter.cc:42-102.
    // Errors remain explicit: unsupported compiled shapes do not become an
    // empty path or an approximate border hit.
    pub fn BorderShapeOuterPath(
        &self,
        cursor: PaintFragmentCursor<'_>,
        rect: PhysicalRect,
    ) -> Result<Box<dyn PathHitTest>, ResidentCursorGeometryError> {
        let style = match cursor.Cursor() {
            FragmentCursor::Physical { fragment, .. } => fragment.Style(),
            FragmentCursor::Inline { item, .. } => item.Style(),
        };
        let identity = cursor
            .paint
            .LayoutObjectIdentity()
            .ok_or(ResidentCursorGeometryError::MissingLayoutOwner)?;
        let reference = identity.BorderShapeOuterReferenceRect(rect, style);
        let path = self
            .paths
            .create_border_shape(style, gfx::RectF::from(reference))
            .map_err(ResidentCursorGeometryError::InvalidBorderShape)?;
        Ok(Box::new(ResidentPath(path)))
    }
}

pub mod child_frame_query;
/// The DOM nodes and frame editing services one query reads.
pub mod dom_nodes;
pub mod editing_positions;
/// Owning production point queries; the facade supplies only borrowed inputs.
pub mod point_queries;
pub mod query_services;

/// Native LayoutObject dispatch over call-scoped resident owners.
pub mod native_dispatch;
mod svg_clip;
pub mod svg_dispatch;

pub mod layout_view_query;
