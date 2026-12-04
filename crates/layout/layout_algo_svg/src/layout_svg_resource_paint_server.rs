//! LayoutSVGResourcePaintServer, the base of the gradient and pattern
//! resources. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_paint_server.{h,cc}.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::LayoutSVGResourceContainer;
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::PaintShader;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

#[repr(C)]
pub struct LayoutSVGResourcePaintServer {
    resource: LayoutSVGResourceContainer,
}
impl LayoutSVGResourcePaintServer {
    pub(crate) fn new(
        element: Option<layout_base::internal::layout_object_factory_set::DOMNode>,
        class: LayoutObjectClass,
    ) -> Self {
        assert!(class.IsSVGPaintServer());
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(class);
        Self { resource }
    }

    /// ApplyShader (layout_svg_resource_paint_server.h:35-41): the shader
    /// `client` paints with over `reference_box` at `opacity`, shared by
    /// `Arc` from the most-derived resource's per-client cache. The caller
    /// resolved this server through `SVGResources::GetPaintServer`, which ran
    /// FindCycle.
    pub fn ShaderFor(
        &self,
        client: &LayoutObject,
        reference_box: foundation::gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        let object: &LayoutObject = self;
        match self.RuntimeClass() {
            LayoutObjectClass::SvgResourcePattern => crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_pattern::LayoutSVGResourcePattern,
            >(object)
            .ShaderFor(client, reference_box, opacity),
            LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient => {
                crate::layout_svg_resource_container::Downcast::<
                    crate::layout_svg_resource_gradient::LayoutSVGResourceGradient,
                >(object)
                .ShaderFor(client, reference_box, opacity)
            }
            other => panic!("{other:?} is not an SVG paint server"),
        }
    }

    /// The most-derived IsChildAllowed override (gradient.cc:174-180;
    /// pattern: LayoutSVGContainer's).
    pub fn IsChildAllowed(
        &self,
        child: *mut LayoutObject,
        style: &layout_style::style::computed_style::ComputedStyle,
    ) -> bool {
        let object: &LayoutObject = self;
        if self.RuntimeClass() == LayoutObjectClass::SvgResourcePattern {
            return crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_pattern::LayoutSVGResourcePattern,
            >(object)
            .IsChildAllowed(child, style);
        }
        crate::layout_svg_resource_container::Downcast::<
            crate::layout_svg_resource_gradient::LayoutSVGResourceGradient,
        >(object)
        .IsChildAllowed(child, style)
    }
}
impl Deref for LayoutSVGResourcePaintServer {
    type Target = LayoutSVGResourceContainer;
    fn deref(&self) -> &Self::Target {
        &self.resource
    }
}
impl DerefMut for LayoutSVGResourcePaintServer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.resource
    }
}
impl Traceable for LayoutSVGResourcePaintServer {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.resource.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourcePaintServer {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass().IsSVGPaintServer()
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourcePaintServer, resource) == 0);
