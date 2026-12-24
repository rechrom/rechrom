// Copyright The Chromium Authors. See third_party/NOTICE.chromium-svg-text-bounds.
#![allow(non_snake_case)]

use foundation::{ To};
use layout_base::internal::layout_object::LayoutObject;

use crate::layout_svg_inline::LayoutSVGInline;
use crate::layout_svg_text::LayoutSVGText;

// core/layout/svg/layout_svg_inline.cc:76-105,
// core/layout/svg/layout_svg_text.cc:328-337.
pub(crate) fn ObjectBoundingBox(object: &LayoutObject) -> gfx::RectF {
    if object.IsSVGText() {
        unsafe { &*To::<LayoutSVGText>(object) }.ObjectBoundingBox()
    } else {
        assert!(object.IsSVGInline());
        unsafe { &*To::<LayoutSVGInline>(object) }.ObjectBoundingBox()
    }
}

// core/layout/svg/layout_svg_inline.cc:115-120, layout_svg_text.cc:328-337.
// The query is a pure read of the completed layout snapshot. The existing
// SvgLayoutSupport assembly slot carries this derived-class operation.
pub(crate) fn StrokeBoundingBox(object: &LayoutObject) -> gfx::RectF {
    let bounds = ObjectBoundingBox(object);
    if bounds.IsEmpty() {
        return bounds;
    }
    ExtendTextBBoxWithStroke(object, bounds)
}

// core/layout/svg/svg_layout_support.cc:254-269. Text shadows affect the
// visual rect but not the decorated bounds used for touch adjustment.
pub(crate) fn ExtendTextBBoxWithStroke(object: &LayoutObject, mut bounds: gfx::RectF) -> gfx::RectF {
    let style = object.StyleRef();
    if style.HasStroke() {
        let viewport = crate::svg_viewport::ResolveViewport(object);
        let dimension =
            ((viewport.width() * viewport.width() + viewport.height() * viewport.height()) / 2.0)
                .sqrt();
        let stroke = crate::svg_length_functions::ValueForUnzoomedLength(
            style.StrokeWidth(),
            style.EffectiveZoom(),
            dimension,
        );
        bounds.Inset(-stroke);
    }
    bounds
}
pub(crate) fn VisualRectInLocalSVGCoordinates(object: &LayoutObject) -> gfx::RectF {
    let mut bounds = StrokeBoundingBox(object);
    let style = object.StyleRef();
    if let Some(shadow) = unsafe { style.TextShadow().as_ref() } {
        shadow.AdjustRectForShadow(&mut bounds);
    }
    bounds
}
