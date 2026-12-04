//! LayoutSVGResourceRadialGradient. Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_radial_gradient.h.
#![allow(non_snake_case)]
use crate::layout_svg_resource_gradient::LayoutSVGResourceGradient;
use crate::layout_svg_resource_paint_server::{LengthAxis, ParseLength};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::paint_input::{PaintRadialShape, PaintShader};
use paint_input_types::layout_input::Offset;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use std::ops::{Deref, DerefMut};

#[repr(C)]
pub struct LayoutSVGResourceRadialGradient {
    gradient: LayoutSVGResourceGradient,
}
impl LayoutSVGResourceRadialGradient {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        Self {
            gradient: LayoutSVGResourceGradient::new(
                element,
                LayoutObjectClass::SvgResourceRadialGradient,
            ),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceRadialGradient"
    }
}

/// SVGRadialGradientElement::CollectGradientAttributes
/// (svg_radial_gradient_element.cc:110-160): cx/cy/r/fx/fy/fr of one radial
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
    read(&mut attributes.cx, "cx");
    read(&mut attributes.cy, "cy");
    read(&mut attributes.radius, "r");
    read(&mut attributes.fx, "fx");
    read(&mut attributes.fy, "fy");
    read(&mut attributes.focal_radius, "fr");
}

/// CenterPoint / FocalPoint / Radius / FocalRadius + BuildGradient
/// (layout_svg_resource_radial_gradient.cc:39-90): defaults cx=cy=r=50%,
/// fr=0%, and the focal point defaults to the center. None when a length
/// does not resolve.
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
    let center = Offset {
        x: length(&attributes.cx, "50%", LengthAxis::X)?,
        y: length(&attributes.cy, "50%", LengthAxis::Y)?,
    };
    output.center = center;
    output.focal = Offset {
        x: attributes
            .fx
            .as_deref()
            .and_then(|value| ParseLength(value, LengthAxis::X, object_bounding_box, viewport))
            .unwrap_or(center.x),
        y: attributes
            .fy
            .as_deref()
            .and_then(|value| ParseLength(value, LengthAxis::Y, object_bounding_box, viewport))
            .unwrap_or(center.y),
    };
    output.radius = length(&attributes.radius, "50%", LengthAxis::Other)?;
    output.focal_radius = length(&attributes.focal_radius, "0%", LengthAxis::Other)?;
    output.radial_shape = PaintRadialShape::kCircle;
    Some(())
}
impl Deref for LayoutSVGResourceRadialGradient {
    type Target = LayoutSVGResourceGradient;
    fn deref(&self) -> &Self::Target {
        &self.gradient
    }
}
impl DerefMut for LayoutSVGResourceRadialGradient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.gradient
    }
}
impl Traceable for LayoutSVGResourceRadialGradient {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.gradient.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceRadialGradient {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourceRadialGradient
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceRadialGradient, gradient) == 0);
