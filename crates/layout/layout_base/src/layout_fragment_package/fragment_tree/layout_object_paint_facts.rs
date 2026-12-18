//! Layout results PrePaint and hit testing read from the live LayoutObject.
//!
//! Chromium's PaintPropertyTreeBuilder (core/paint/paint_property_tree_builder.cc),
//! PrePaintTreeWalk, BoxPaintInvalidator and the hit-test painters read these
//! facts on `object_`, `To<LayoutBox>(object_)`, its PaintLayerScrollableArea
//! or the LayoutSVG object itself. They are methods on the live LayoutObject
//! here, lent through `FragmentPaintData::GetLayoutObject`, so no reader goes
//! through the `PaintProperties` copy fields.
//!
//! Cost: each method reads its owner directly. The sticky constraint
//! conversion (`StickyPaintConstraint`) is the only projection that builds a
//! value; callers run it only where PaintPropertyTreeBuilder builds the
//! StickyTranslation node (under NeedsPaintPropertyUpdate). The scroll path
//! reads `StickyPaintOffset` / `HasStickyPaintConstraint` / `PaintScrollOffset`,
//! which do no conversion beyond the LayoutUnit -> f64 read.

#![allow(non_snake_case)]

use super::*;
use crate::internal::boundary::layout_boundary as live;

/// LayoutUnit::ToDouble (platform/geometry/layout_unit.h) over the raw
/// value, as the boundary's `Number` reads it.
#[inline]
fn Number(value: foundation::LayoutUnit) -> f64 {
    f64::from(value.RawValue()) / foundation::LayoutUnit::kFixedPointDenominator as f64
}

impl LayoutObject {
    /// The LayoutBoxModelObject of a `position: sticky` object, or null.
    #[inline]
    fn StickyBoxModel(&self) -> Option<&LayoutBoxModelObject> {
        if self.StyleRef().GetPosition() != style_values::EPosition::kSticky {
            return None;
        }
        unsafe {
            foundation::DynamicTo::<LayoutBoxModelObject>(self as *const LayoutObject).as_ref()
        }
    }

    /// LayoutBoxModelObject::StickyPositionOffset() of a sticky box
    /// (core/layout/layout_box_model_object.cc), the translation
    /// PaintPropertyTreeBuilder::UpdateStickyTranslation applies
    /// (paint_property_tree_builder.cc:917-940). Zero for any other object.
    pub fn StickyPaintOffset(&self) -> Offset {
        self.StickyBoxModel().map_or(Offset::default(), |box_model| {
            let offset = box_model.StickyPositionOffset();
            Offset {
                x: Number(offset.left),
                y: Number(offset.top),
            }
        })
    }

    /// NeedsStickyTranslation (paint_property_tree_builder.cc): the sticky
    /// box has StickyConstraints for at least one axis. Reads the
    /// FragmentData rare-data pointers only; no constraint conversion.
    pub fn HasStickyPaintConstraint(&self) -> bool {
        self.StickyBoxModel()
            .is_some_and(LayoutBoxModelObject::HasStickyConstraints)
    }

    /// StickyPositionScrollingConstraints::HasScrollDependentOffset of the
    /// sticky box's live constraints, the condition under which
    /// CompositingReasonsForScrollDependentPosition
    /// (compositing_reason_finder.cc:325-333) gives kStickyPosition.
    pub fn HasStickyScrollDependentOffset(&self) -> bool {
        self.StickyBoxModel().is_some_and(|box_model| {
            box_model.HasStickyConstraints()
                && box_model.StickyConstraints().HasScrollDependentOffset()
        })
    }

    /// The compositor's sticky constraint basis (CompositorStickyConstraint,
    /// paint_property_tree_builder.cc:941-1003) converted from the box's
    /// StickyPositionScrollingConstraints. Call it only where the
    /// StickyTranslation node is (re)built, under NeedsPaintPropertyUpdate.
    pub fn StickyPaintConstraint(&self) -> Option<StickyPositionPaintData> {
        if !self.HasStickyPaintConstraint() {
            return None;
        }
        live::LiveStickyPaintProperties(self as *const LayoutObject).1
    }

    /// The scroll offset PaintPropertyTreeBuilder::UpdateScrollTranslation
    /// applies (paint_property_tree_builder.cc:3516-3561): the element's
    /// committed scroll input, or the object's own
    /// PaintLayerScrollableArea::GetScrollOffset for scroll owners without a
    /// source element.
    pub fn PaintScrollOffset(&self) -> Offset {
        live::LiveScrollOffset(self)
    }

    /// TextCombinePainter's inputs of an anonymous LayoutTextCombine
    /// (core/paint/text_combine_painter.cc:35-48, layout_text_combine.cc:189-212);
    /// `None` for any other object.
    pub fn PaintTextCombine(&self) -> Option<TextCombinePaintData> {
        live::LiveTextCombine(self)
    }

    /// LayoutSVGShape's retained path data (LayoutSVGShape::GetPath and its
    /// local transform); `None` for any other object.
    pub fn PaintSvgShape(&self) -> Option<&Arc<SvgShapeData>> {
        live::LiveSvgShape(self).flatten()
    }

    /// LayoutObject::ObjectBoundingBox of an SVG child in its local user
    /// space (a container's union of its children), as
    /// SVGResources::ReferenceBoxForEffects reads it for the fill-box of a
    /// CSS mask or clip on an SVG container; `None` for any other object.
    pub fn PaintSvgObjectBoundingBox(&self) -> Option<gfx::RectF> {
        if !self.IsSVGChild() {
            return None;
        }
        crate::internal::layout_pass_scope::LayoutPassScope::ResidentSvgSupport()
            .object_bounding_box
            .map(|query| query(self))
    }

    /// LayoutObject::StrokeBoundingBox of an SVG child in its local user
    /// space (LayoutSVGShape's path/cap/join-aware stroke bounds, a
    /// container's union of its children), as
    /// SVGResources::ReferenceBoxForEffects reads it for stroke-box (and the
    /// SVG border-box alias); `None` for any other object.
    pub fn PaintSvgStrokeBoundingBox(&self) -> Option<gfx::RectF> {
        if !self.IsSVGChild() {
            return None;
        }
        crate::internal::layout_pass_scope::LayoutPassScope::ResidentSvgSupport()
            .stroke_bounding_box
            .map(|query| query(self))
    }

    /// SVGViewportResolver(object).ResolveViewport() of an SVG child: the
    /// viewport SVGElementResourceClient::UpdateFilterData passes to its
    /// FilterEffectBuilder (core/layout/svg/svg_resources.cc, UpdateFilterData)
    /// so userSpaceOnUse filter and primitive percentages resolve against the
    /// nearest SVG viewport; `None` for any other object (a PaintLayer owner
    /// uses PaintLayer::FilterViewport instead).
    pub fn PaintSvgFilterViewport(&self) -> Option<gfx::SizeF> {
        if !self.IsSVGChild() {
            return None;
        }
        crate::internal::layout_pass_scope::LayoutPassScope::ResidentSvgSupport()
            .viewport_size
            .map(|query| query(self))
    }

    /// LayoutSVG LocalSVGTransform (paint_property_tree_builder.cc
    /// UpdateTransformForSVGChild).
    pub fn PaintSvgLocalTransform(&self) -> Option<TransformMatrix> {
        live::LiveSvgPaintGeometry(self).and_then(|(transform, _, _)| transform)
    }

    /// LayoutSVGRoot / LayoutSVGViewportContainer viewport geometry
    /// (LocalToBorderBoxTransform, viewport clip).
    pub fn PaintSvgViewport(&self) -> Option<SvgViewportGeometry> {
        live::LiveSvgPaintGeometry(self).and_then(|(_, viewport, _)| viewport)
    }

    /// The SVG child's decorated local visual rect
    /// (LayoutObject::VisualRectInLocalSVGCoordinates).
    pub fn PaintSvgVisualRect(&self) -> Option<FragmentPaintRect> {
        live::LiveSvgPaintGeometry(self).and_then(|(_, _, visual_rect)| visual_rect)
    }

    /// SVGResources::ReferenceBoxForEffects(kViewBox) of the element.
    pub fn PaintSvgViewBox(&self) -> Option<SvgViewBoxData> {
        live::LiveSvgViewBox(self).flatten()
    }

    /// LayoutBox::HasClip / ClipRect, the CssClip node's rect
    /// (paint_property_tree_builder.cc UpdateCssClip).
    pub fn PaintCssClip(&self) -> Option<FragmentPaintRect> {
        unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(
                self as *const LayoutObject,
            )
            .as_ref()
        }
        .and_then(live::LiveCssClip)
    }

    /// CSSMaskPainter::MaskBoundingBox (core/paint/css_mask_painter.cc:44-98).
    pub fn PaintCssMaskBoundingBox(&self) -> Option<FragmentPaintRect> {
        live::LiveCssMaskBoundingBox(self)
    }

    /// LayoutBox::ScrollableOverflowRect(); `None` for objects that are not
    /// boxes.
    pub fn PaintScrollableOverflow(&self) -> Option<FragmentPaintRect> {
        live::LiveScrollableOverflow(self)
    }

    /// LayoutBox::GetBackgroundPaintLocation(); BorderBox for objects that
    /// are not boxes.
    pub fn PaintBackgroundLocation(&self) -> BackgroundPaintLocation {
        unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(
                self as *const LayoutObject,
            )
            .as_ref()
        }
        .map_or(BackgroundPaintLocation::BorderBox, live::LiveBackgroundPaintLocation)
    }

    /// LayoutBoxModelObject::BackgroundTransfersToView()
    /// (core/layout/layout_box_model_object.cc:1123-1151): the document
    /// element, or the first body whose background propagates to the canvas.
    /// Rechrom's isolated SVG documents opt out through
    /// ViewPainter::ShouldApplyRootBackgroundBehavior (view_painter.cc:461).
    pub fn PaintBackgroundTransfersToView(&self) -> bool {
        let model = foundation::DynamicTo::<LayoutBoxModelObject>(self as *const LayoutObject);
        !model.is_null()
            && (self.IsDocumentElement() || self.IsBody())
            && self.ShouldApplyRootBackgroundBehaviorForLayout()
            && unsafe { &*model }.BackgroundTransfersToViewDefault()
    }

    /// NeedsElementCanvasTransform and its matrix
    /// (paint_property_tree_builder.cc:592-608): the canvas LayoutObject the
    /// drawn element belongs to and the element's used canvas transform. The
    /// identity node is required even before an element transform is set.
    pub fn ElementCanvasTransformInput(&self) -> Option<(Option<usize>, TransformMatrix)> {
        if self.IsText()
            || self.IsSVGChild()
            || !self.IsBoxModelObject()
            || !self.IsInCanvasSubtree()
        {
            return None;
        }
        let node = self.GetNode()?;
        if !node.IsElementNode()
            || !foundation::RuntimeEnabledFeatures::ElementCanvasTransformEnabled()
        {
            return None;
        }
        let canvas = self.CanvasForDrawingLayoutObjectInfo()?;
        let matrix = node.UsedCanvasTransform().map_or_else(
            || gfx::Transform::default().GetColMajor(),
            |m| m.GetColMajor(),
        );
        Some((
            (!canvas.is_null()).then_some(canvas as usize),
            TransformMatrix { values: matrix },
        ))
    }

    /// LayoutBox::MarginOutsets() (layout_box.cc), the used margins the
    /// margin-box reference box expands the border box by
    /// (core/paint/clip_path_clipper.cc, GeometryBox::kMarginBox). Zero for
    /// objects that are not boxes.
    pub fn PaintMarginOutsets(&self) -> Edges {
        unsafe {
            foundation::DynamicTo::<crate::internal::layout_box::LayoutBox>(
                self as *const LayoutObject,
            )
            .as_ref()
        }
        .map_or(Edges::default(), |layout_box| {
            let margins = layout_box.MarginOutsets();
            Edges {
                top: Number(margins.top),
                right: Number(margins.right),
                bottom: Number(margins.bottom),
                left: Number(margins.left),
            }
        })
    }
}
