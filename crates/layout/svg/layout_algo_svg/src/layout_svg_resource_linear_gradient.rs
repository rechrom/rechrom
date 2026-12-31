//! LayoutSVGResourceLinearGradient. Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_linear_gradient.h:31-57.
#![allow(non_snake_case)]
use crate::layout_svg_resource_gradient::LayoutSVGResourceGradient;
use crate::layout_svg_resource_paint_server::{LengthAxis, ParseLength};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::paint_input::PaintShader;
use paint_input_types::layout_input::Offset;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use std::ops::{Deref, DerefMut};

#[repr(C)]
pub struct LayoutSVGResourceLinearGradient {
    gradient: LayoutSVGResourceGradient,
}
impl LayoutSVGResourceLinearGradient {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        Self {
            gradient: LayoutSVGResourceGradient::new(
                element,
                LayoutObjectClass::SvgResourceLinearGradient,
            ),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceLinearGradient"
    }
}

/// SVGLinearGradientElement::CollectGradientAttributes
/// (svg_linear_gradient_element.cc:96-126): x1/y1/x2/y2 of one linear
/// gradient of the href chain, when not already supplied.
pub(crate) fn CollectGradientAttributes(
    node: LiveNode<'_>,
    attributes: &mut crate::layout_svg_resource_gradient::GradientAttributes,
) {
    let read = |slot: &mut Option<String>, name: &str| {
        if slot.is_none() {
            *slot = node.FastGetAttribute(name).map(str::to_owned);
        }
    };
    read(&mut attributes.x1, "x1");
    read(&mut attributes.y1, "y1");
    read(&mut attributes.x2, "x2");
    read(&mut attributes.y2, "y2");
}

/// StartPoint / EndPoint + BuildGradient
/// (layout_svg_resource_linear_gradient.cc:39-74): the gradient vector in
/// the gradient's units (defaults x1=0%, y1=0%, x2=100%, y2=0%). None when a
/// length does not resolve.
pub(crate) fn BuildGradient(
    attributes: &crate::layout_svg_resource_gradient::GradientAttributes,
    object_bounding_box: bool,
    viewport: Option<(f64, f64, f64, f64)>,
    output: &mut PaintShader,
) -> Option<()> {
    let length = |value: &Option<String>, default: &str, axis| {
        ParseLength(
            value.as_deref().unwrap_or(default),
            axis,
            object_bounding_box,
            viewport,
        )
    };
    output.start = Offset {
        x: length(&attributes.x1, "0%", LengthAxis::X)?,
        y: length(&attributes.y1, "0%", LengthAxis::Y)?,
    };
    output.end = Offset {
        x: length(&attributes.x2, "100%", LengthAxis::X)?,
        y: length(&attributes.y2, "0%", LengthAxis::Y)?,
    };
    Some(())
}
impl Deref for LayoutSVGResourceLinearGradient {
    type Target = LayoutSVGResourceGradient;
    fn deref(&self) -> &Self::Target {
        &self.gradient
    }
}
impl DerefMut for LayoutSVGResourceLinearGradient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.gradient
    }
}
impl Traceable for LayoutSVGResourceLinearGradient {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.gradient.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceLinearGradient {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourceLinearGradient
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceLinearGradient, gradient) == 0);
