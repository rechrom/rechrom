// Copyright The Chromium Authors. See third_party/README.md and the pinned
// Chromium sources recorded in the nested-SVG evidence manifest.
#![allow(non_snake_case)]

use crate::layout_svg_root::LayoutSVGRoot;
use crate::layout_svg_viewport_container::LayoutSVGViewportContainer;
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::{UnsupportedLayout};
use style_values::{EOverflow, ETransformBox};
use layout_base::fragment_tree::{FragmentPaintRect, SvgViewportGeometry};
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_input::{Offset, Size, SvgViewBoxData, TransformMatrix};
use layout_base::internal::layout_object::LayoutObject;
use layout_style::style::style_transform::{
    ApplyIndependentTransformProperties, ApplyMotionPath, ApplyTransformOperations,
    ApplyTransformOrigin, TransformBoxContext,
};

pub(crate) fn Unsupported(reason: &'static str) -> ! {
    std::panic::panic_any(UnsupportedLayout::new(reason))
}

pub(crate) fn ViewBox(object: &LayoutObject) -> Option<SvgViewBoxData> {
    // SVGSVGElement::CurrentViewBox / SVGMarkerElement viewBox of GetNode().
    object.GetNode().and_then(|node| node.SVGViewBox())
}

// core/svg/svg_length_functions.cc:44-70. A nested viewport's own lengths
// resolve against its parent viewport, never against its own viewBox.
pub(crate) fn ResolveViewport(object: &LayoutObject) -> gfx::SizeF {
    let mut ancestor = object.Parent();
    while let Some(parent) = unsafe { ancestor.as_ref() } {
        if parent.IsSVGRoot() || parent.IsSVGViewportContainer() {
            if let Some(view_box) = ViewBox(parent).filter(|v| v.width > 0.0 && v.height > 0.0) {
                return gfx::SizeF::new(view_box.width as f32, view_box.height as f32);
            }
            if parent.IsSVGRoot() {
                let root = unsafe { &*ancestor.cast::<LayoutSVGRoot>() };
                let size = root.ViewportSize();
                return gfx::SizeF::new(
                    size.width() / root.StyleRef().EffectiveZoom(),
                    size.height() / root.StyleRef().EffectiveZoom(),
                );
            }
            return unsafe { &*ancestor.cast::<LayoutSVGViewportContainer>() }
                .Viewport()
                .size();
        }
        ancestor = parent.Parent();
    }
    gfx::SizeF::default()
}

// core/svg/svg_preserve_aspect_ratio.cc::ComputeTransform. This is the one
// layout-owned viewBox calculation used by both outer and nested viewports.
pub(crate) fn ViewBoxTransform(
    view_box: Option<SvgViewBoxData>,
    size: gfx::SizeF,
) -> AffineTransform {
    let Some(view_box) = view_box else {
        return AffineTransform::default();
    };
    if view_box.width <= 0.0
        || view_box.height <= 0.0
        || size.width() <= 0.0
        || size.height() <= 0.0
    {
        return AffineTransform::default();
    }
    let mut sx = size.width() as f64 / view_box.width;
    let mut sy = size.height() as f64 / view_box.height;
    let mut x = 0.0;
    let mut y = 0.0;
    if !view_box.preserve_none {
        let scale = if view_box.slice {
            sx.max(sy)
        } else {
            sx.min(sy)
        };
        sx = scale;
        sy = scale;
        let align = |spare: f64, alignment: i8| {
            if alignment < 0 {
                0.0
            } else if alignment > 0 {
                spare
            } else {
                spare * 0.5
            }
        };
        x = align(
            size.width() as f64 - view_box.width * scale,
            view_box.align_x,
        );
        y = align(
            size.height() as f64 - view_box.height * scale,
            view_box.align_y,
        );
    }
    let mut transform =
        AffineTransform::new(sx, 0.0, 0.0, sy, x - view_box.x * sx, y - view_box.y * sy);
    if let Some(view) = view_box.view_transform {
        transform.PreConcat(AffineTransform::new(
            view.values[0],
            view.values[1],
            view.values[4],
            view.values[5],
            view.values[12],
            view.values[13],
        ));
    }
    transform
}

/// TransformHelper::DependsOnReferenceBox (core/layout/svg/transform_helper.cc:
/// 32-39,64-78). Translations ignore the origin but may depend on box size.
fn DependsOnReferenceBox(object: &LayoutObject) -> bool {
    use foundation::{transform_operations::BoxSizeDependency, TransformOperation};

    let style = object.StyleRef();
    let origin = style.GetTransformOrigin();
    let fixed_origin = style.TransformBox() == ETransformBox::kViewBox
        && origin.X().IsFixed() && origin.Y().IsFixed();
    (!fixed_origin
        && style.RequireTransformOrigin(
            ApplyTransformOrigin::kIncludeTransformOrigin,
            ApplyMotionPath::kExcludeMotionPath,
        ))
        || style.Transform().BoxSizeDependencies(0) != BoxSizeDependency::kDependsNone
        || unsafe { style.Translate().as_ref() }
            .is_some_and(|op| op.BoxSizeDependencies() != BoxSizeDependency::kDependsNone)
        || style.HasOffset()
}

/// LayoutSVGModelObject::CheckForImplicitTransformChange
/// (layout_svg_model_object.cc:125-141). Keep the viewport dependency for
/// the next layout even when this pass did not change the reference box.
pub(crate) fn UpdateTransformForReferenceBox(
    object: &mut LayoutObject,
    viewport_changed: bool,
    bounds_changed: bool,
) -> bool {
    if !DependsOnReferenceBox(object) {
        return false;
    }
    let view_box = object.StyleRef().TransformBox() == ETransformBox::kViewBox;
    let changed = if view_box { viewport_changed } else { bounds_changed };
    if changed {
        object.SetNeedsPaintPropertyUpdate();
    }
    view_box
}

// cpp: transform_helper.cc:93-117. The reference box is zoomed before
// applying transform operations, for both layout and CSSOM.
pub(crate) fn ComputeReferenceBox(object: &LayoutObject) -> gfx::RectF {
    let style = object.StyleRef();
    let reference = match style.UsedTransformBox(TransformBoxContext::kSvg) {
        ETransformBox::kFillBox => crate::svg_resources::ObjectBoundingBox(object),
        ETransformBox::kStrokeBox => crate::svg_resources::StrokeBoundingBox(object),
        ETransformBox::kViewBox => gfx::RectF::new(gfx::PointF::default(), ResolveViewport(object)),
        _ => unreachable!("SVG used transform-box is fill-box, stroke-box or view-box"),
    };
    let zoom = style.EffectiveZoom();
    gfx::RectF::new(
        gfx::PointF::new(reference.x() * zoom, reference.y() * zoom),
        gfx::SizeF::new(reference.width() * zoom, reference.height() * zoom),
    )
}

// core/layout/svg/transform_helper.cc:119-167. Reuse canonical ComputedStyle's
// transform implementation; no CSS parsing or projected-style reconstruction.
pub(crate) fn LocalTransform(object: &LayoutObject) -> AffineTransform {
    let style = object.StyleRef();
    if !style.HasTransform() {
        return AffineTransform::default();
    }
    ComputeTransform(
        object,
        ComputeReferenceBox(object),
        ApplyTransformOrigin::kIncludeTransformOrigin,
    )
}

pub(crate) fn ComputeTransform(
    object: &LayoutObject,
    reference: gfx::RectF,
    origin: ApplyTransformOrigin,
) -> AffineTransform {
    let style = object.StyleRef();
    let zoom = style.EffectiveZoom();
    let mut transform = gfx::Transform::default();
    style.ApplyTransformRectF::<LayoutBox>(
        &mut transform,
        None,
        &reference,
        ApplyTransformOperations::kIncludeTransformOperations,
        origin,
        ApplyMotionPath::kIncludeMotionPath,
        ApplyIndependentTransformProperties::kIncludeIndependentTransformProperties,
    );
    if zoom != 1.0 {
        transform.Zoom(1.0 / zoom);
    }
    AffineTransform::FromTransform(&transform)
}

pub(crate) fn Matrix(transform: AffineTransform) -> TransformMatrix {
    let mut result = TransformMatrix::default();
    result.values[0] = transform.A();
    result.values[1] = transform.B();
    result.values[4] = transform.C();
    result.values[5] = transform.D();
    result.values[12] = transform.E();
    result.values[13] = transform.F();
    result
}
pub(crate) fn Rect(rect: gfx::RectF) -> FragmentPaintRect {
    FragmentPaintRect {
        offset: Offset {
            x: rect.x() as f64,
            y: rect.y() as f64,
        },
        size: Size {
            width: rect.width() as f64,
            height: rect.height() as f64,
        },
    }
}
pub(crate) fn Geometry(
    object: &LayoutObject,
    viewport: gfx::RectF,
    content: AffineTransform,
    nested: bool,
) -> SvgViewportGeometry {
    let disabled = viewport.width() <= 0.0
        || viewport.height() <= 0.0
        || ViewBox(object).is_some_and(|v| v.width <= 0.0 || v.height <= 0.0);
    // core/layout/svg/svg_layout_support.cc:224-235 and
    // core/paint/paint_property_tree_builder.cc:3308-3318. SVG uses overflow-x
    // and does not establish a CSS scroll container.
    let clips = nested
        && matches!(
            object.StyleRef().OverflowX(),
            EOverflow::kHidden | EOverflow::kClip | EOverflow::kScroll
        );
    let clip = if disabled {
        Some(FragmentPaintRect::default())
    } else if clips {
        Some(Rect(content.Inverse().MapRect(viewport)))
    } else {
        None
    };
    SvgViewportGeometry {
        viewport: Rect(viewport),
        content_transform: Matrix(content),
        clip,
        disabled,
        is_document_element: object.IsDocumentElement(),
        inline_root_pixel_snapping_scale_adjustment:
            foundation::RuntimeEnabledFeatures::SvgInlineRootPixelSnappingScaleAdjustmentEnabled(),
    }
}
