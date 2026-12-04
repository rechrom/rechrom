//! LayoutSVGResourceLinearGradient. Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_linear_gradient.h:31-57.
#![allow(non_snake_case)]
use crate::layout_svg_resource_gradient::LayoutSVGResourceGradient;
use foundation::{Traceable, Visitor};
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
