//! LayoutSVGImage, the layout object of an SVG `<image>` element.
//!
//! Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_image.cc:49-262 and layout_svg_image.h. Like
//! LayoutSVGShape in this package, the object keeps LayoutBlockFlow storage
//! for the resident fragment ABI; its SVG geometry (the object bounding box
//! in local user space) lives on the object, as Chromium's
//! `object_bounding_box_` does.
#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::{Traceable, Visitor};
use layout_base::internal::block_node::BlockNode;
use layout_base::internal::constraint_space_builder::ConstraintSpaceBuilder;
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_input::{Offset, SvgImagePaintData, SvgViewBoxData};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::natural_sizing_info::{
    ConcreteObjectSizeF, NaturalSizingInfo, ResolveHeightForRatioF, ResolveWidthForRatioF,
};

// cpp: core/layout/svg/layout_svg_image.h
#[repr(C)]
pub struct LayoutSVGImage {
    flow: LayoutBlockFlow,
    pub(crate) effect_bounds: crate::svg_effect_bounds::SvgEffectBoundsCache,
    object_bounding_box: gfx::RectF,
}

impl LayoutSVGImage {
    // cpp: layout_svg_image.cc:49-53
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let flow = LayoutBlockFlow::new(element);
        flow.SetRuntimeClass(LayoutObjectClass::SvgImage);
        Self {
            flow,
            effect_bounds: Default::default(),
            object_bounding_box: gfx::RectF::default(),
        }
    }

    pub fn GetName(&self) -> &'static str {
        "LayoutSVGImage"
    }

    pub fn CanHaveChildren(&self) -> bool {
        false
    }

    pub fn IsSVG(&self) -> bool {
        true
    }

    // cpp: layout_svg_image.h ObjectBoundingBox / StrokeBoundingBox /
    // DecoratedBoundingBox all answer `object_bounding_box_`.
    pub fn ObjectBoundingBox(&self) -> gfx::RectF {
        self.object_bounding_box
    }

    /// LayoutImageResource::GetNaturalDimensions(1) of the loaded image: a
    /// decoded image's natural size and ratio (layout_image_resource.cc).
    fn ImageNaturalSizingInfo(&self) -> Option<NaturalSizingInfo> {
        let image = self.SVGImageResource()?;
        let size = gfx::SizeF::new(image.natural_width as f32, image.natural_height as f32);
        if size.IsEmpty() {
            return None;
        }
        Some(NaturalSizingInfo::MakeFixed(&size))
    }

    // cpp: layout_svg_image.cc:94-137
    fn CalculateObjectSize(&self) -> gfx::SizeF {
        let style = self.StyleRef();
        let viewport = crate::svg_viewport::ResolveViewport(self);
        let style_size = crate::svg_length_functions::VectorForLengthPair(
            style.Width(),
            style.Height(),
            style.EffectiveZoom(),
            &viewport,
        );
        let width_is_auto = style_size.x() < 0.0 || style.Width().IsAuto();
        let height_is_auto = style_size.y() < 0.0 || style.Height().IsAuto();
        if !width_is_auto && !height_is_auto {
            return gfx::SizeF::new(style_size.x(), style_size.y());
        }
        // LayoutReplaced::kDefaultWidth / kDefaultHeight.
        let default_object_size = gfx::SizeF::new(300.0, 150.0);
        // `!image_resource_->HasImage() || image_resource_->ErrorOccurred()`.
        let Some(sizing_info) = self.ImageNaturalSizingInfo() else {
            return gfx::SizeF::new(style_size.x(), style_size.y());
        };
        let concrete_object_size = ConcreteObjectSizeF(&sizing_info, &default_object_size);
        if width_is_auto && height_is_auto {
            return concrete_object_size;
        }
        let has_intrinsic_ratio = !sizing_info.aspect_ratio.IsEmpty();
        if height_is_auto {
            if has_intrinsic_ratio {
                return gfx::SizeF::new(
                    style_size.x(),
                    ResolveHeightForRatioF(style_size.x(), &sizing_info.aspect_ratio),
                );
            }
            return gfx::SizeF::new(style_size.x(), concrete_object_size.height());
        }
        if has_intrinsic_ratio {
            return gfx::SizeF::new(
                ResolveWidthForRatioF(style_size.y(), &sizing_info.aspect_ratio),
                style_size.y(),
            );
        }
        gfx::SizeF::new(concrete_object_size.width(), style_size.y())
    }

    // cpp: layout_svg_image.cc:139-150
    fn UpdateBoundingBox(&mut self) -> bool {
        let old_object_bounding_box = self.object_bounding_box;
        let style = self.StyleRef();
        let viewport = crate::svg_viewport::ResolveViewport(self);
        let origin = crate::svg_length_functions::VectorForLengthPair(
            style.X(),
            style.Y(),
            style.EffectiveZoom(),
            &viewport,
        );
        let size = self.CalculateObjectSize();
        self.object_bounding_box =
            gfx::RectF::new(gfx::PointF::new(origin.x(), origin.y()), size);
        old_object_bounding_box != self.object_bounding_box
    }

    // cpp: layout_svg_image.cc:152-171
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        let bounds_changed = self.UpdateBoundingBox();
        if bounds_changed {
            // UpdateAfterSVGLayout (layout_svg_image.cc:173-195):
            // SetShouldDoFullPaintInvalidation for the changed bounds.
            self.SetShouldDoFullPaintInvalidation();
            if self.EverHadLayout() {
                crate::svg_resources::InvalidateEffects(self);
            }
        }
        // LayoutSVGImage::UpdateSVGLayout (layout_svg_image.cc:162-195).
        let transform_depends_on_viewport = crate::svg_viewport::UpdateTransformForReferenceBox(
            self, info.viewport_changed, bounds_changed,
        );
        let style = self.StyleRef();
        let has_viewport_dependence = transform_depends_on_viewport
            || style.Width().HasPercent()
            || style.Height().HasPercent()
            || style.X().HasPercent()
            || style.Y().HasPercent();
        // The resident fragment ABI: a zero-sized NG box, as LayoutSVGShape.
        let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
            style.GetWritingMode(),
            style.GetWritingDirection(),
            true,
            true,
            false,
        );
        builder.SetAvailableSize(LogicalSize::default());
        let space = builder.ToConstraintSpace();
        BlockNode::new((self as *mut Self).cast()).Layout(
            &space,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        // A transform-box depending on the reference box is reflected by
        // LocalSVGTransform, computed from the live style and the new box.
        SVGLayoutResult::new(true, has_viewport_dependence)
    }

    // cpp: layout_svg_image.cc:249-262. A fixed-size image can finish
    // decoding after a parent mask or pattern has cached its paint record.
    pub fn ImageChanged(&mut self) {
        crate::svg_resources::MarkForLayoutAndParentResourceInvalidation(self, false);
        if self.CalculateObjectSize() != self.object_bounding_box.size() {
            self.SetNeedsLayout(
                &raw const layout_base::internal::layout_invalidation_reason::kSizeChanged,
            );
        }
        self.SetShouldDoFullPaintInvalidationWithoutLayoutChange(
            foundation::PaintInvalidationReason::kImage,
        );
    }

    /// What SVGImagePainter reads from this object (svg_image_painter.cc:
    /// 40-171): the image resource, ObjectBoundingBox() and the element's
    /// preserveAspectRatio (SVGAnimatedPreserveAspectRatio; an invalid value
    /// keeps the initial xMidYMid meet).
    pub fn PaintData(&self) -> SvgImagePaintData {
        let mut aspect = SvgViewBoxData::default();
        let authored = self
            .GetNode()
            .and_then(|node| node.FastGetAttribute("preserveAspectRatio"));
        if !crate::layout_svg_resource_paint_server::ApplyPreserveAspectRatio(&mut aspect, authored)
        {
            aspect = SvgViewBoxData::default();
        }
        let bounds = self.object_bounding_box;
        SvgImagePaintData {
            resource_id: self.SVGImageResource().map(|image| image.id),
            bounds_offset: Offset {
                x: f64::from(bounds.x()),
                y: f64::from(bounds.y()),
            },
            bounds_width: f64::from(bounds.width()),
            bounds_height: f64::from(bounds.height()),
            preserve_none: aspect.preserve_none,
            slice: aspect.slice,
            align_x: aspect.align_x,
            align_y: aspect.align_y,
        }
    }
}

/// SVGImagePainter::PaintForeground for a retained resource subtree.
/// Missing resources do not paint until ImageChanged invalidates the record.
pub(crate) fn ImageCommand(
    style: &layout_style::style::computed_style::ComputedStyle,
    image: SvgImagePaintData,
    transform: paint_input_types::layout_input::TransformMatrix,
) -> Option<paint_input_types::paint_input::SvgPatternCommand> {
    use paint_input_types::paint_input::{SvgPatternCommand, SvgPatternImage};
    let resource_id = image.resource_id.filter(|id| *id != 0)?;
    if image.bounds_width <= 0.0 || image.bounds_height <= 0.0 {
        return None;
    }
    Some(SvgPatternCommand::DrawImage(SvgPatternImage {
        resource_id,
        image_interpolation_quality: style.GetInterpolationQuality(),
        dynamic_range_limit: *style.GetDynamicRangeLimit(),
        destination_offset: image.bounds_offset,
        destination_width: image.bounds_width,
        destination_height: image.bounds_height,
        preserve_none: image.preserve_none,
        align_x: image.align_x,
        align_y: image.align_y,
        slice: image.slice,
        transform,
        color_scheme_flags_is_normal: style.ColorSchemeFlagsIsNormal(),
        used_dark_color_scheme: matches!(
            style.UsedColorScheme(),
            layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
        ),
        ..SvgPatternImage::default()
    }))
}

impl Deref for LayoutSVGImage {
    type Target = LayoutBlockFlow;
    fn deref(&self) -> &Self::Target {
        &self.flow
    }
}

impl DerefMut for LayoutSVGImage {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.flow
    }
}

const _: () = assert!(std::mem::offset_of!(LayoutSVGImage, flow) == 0);

impl Traceable for LayoutSVGImage {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.flow.Trace(visitor);
    }
}

impl foundation::DowncastFrom<LayoutObject> for LayoutSVGImage {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGImage()
    }
}

// cpp: layout_svg_image.cc:62-85. LayoutSVGModelObject::StyleDidChange
// (layout_svg_model_object.cc) then drops the cached content of the
// resources this image sits in (clipPath, mask, pattern).
pub fn SvgImageStyleDidChange(
    flow: &mut LayoutBlockFlow,
    difference: layout_style::style::style_difference::StyleDifference,
    old: *const layout_style::style::computed_style::ComputedStyle,
    new: &layout_style::style::computed_style::ComputedStyle,
    context: &layout_base::internal::layout_object::StyleChangeContext,
) {
    let length_attribute_changed = unsafe { old.as_ref() }.is_some_and(|old| {
        old.X() != new.X()
            || old.Y() != new.Y()
            || old.Width() != new.Width()
            || old.Height() != new.Height()
    });
    flow.StyleDidChange(difference, old, new, context);
    if length_attribute_changed && flow.EverHadLayout() {
        flow.SetNeedsLayout(
            &raw const layout_base::internal::layout_invalidation_reason::kStyleChange,
        );
    }
    crate::layout_svg_resource_container::StyleChanged(flow, difference);
}
