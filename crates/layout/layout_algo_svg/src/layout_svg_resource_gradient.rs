//! LayoutSVGResourceGradient, the shared base of the linear and radial
//! gradient resources. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_gradient.{h,cc}.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::{kPaintInvalidation, SVGResourceClientKey};
use crate::layout_svg_resource_paint_server::LayoutSVGResourcePaintServer;
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::PaintShader;
use layout_style::style::computed_style::ComputedStyle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

#[repr(C)]
pub struct LayoutSVGResourceGradient {
    server: LayoutSVGResourcePaintServer,
    // gradient_map_ (gradient.h:72-74): the per-client gradient, shared by
    // `Arc`. Filled after SVGResources::GetPaintServer ran FindCycle.
    gradient_map: RefCell<HashMap<SVGResourceClientKey, Arc<PaintShader>>>,
}
impl LayoutSVGResourceGradient {
    pub(crate) fn new(
        element: Option<layout_base::internal::layout_object_factory_set::DOMNode>,
        class: LayoutObjectClass,
    ) -> Self {
        assert!(matches!(
            class,
            LayoutObjectClass::SvgResourceLinearGradient
                | LayoutObjectClass::SvgResourceRadialGradient
        ));
        Self {
            server: LayoutSVGResourcePaintServer::new(element, class),
            gradient_map: RefCell::new(HashMap::new()),
        }
    }

    /// layout_svg_resource_gradient.cc:81-87.
    /// SVGGradientElement::InvalidateDependentGradients is the DOM's
    /// href-chain invalidation; the document resource owner still runs it.
    pub fn RemoveAllClientsFromCache(&self) {
        self.gradient_map.borrow_mut().clear();
        self.MarkAllClientsForInvalidation(kPaintInvalidation);
    }

    /// layout_svg_resource_gradient.cc:89-98.
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        self.gradient_map.borrow_mut().remove(&client).is_some()
    }

    /// ApplyShader (layout_svg_resource_gradient.cc:145-172): the gradient
    /// for `client` over `reference_box`.
    ///
    /// Phase LD R0: None; painters read the paint server Style resolved
    /// (`DocumentStyleResources()`, the copy path R2 deletes). R1 builds
    /// BuildGradientData here and caches it in `gradient_map`.
    pub fn ShaderFor(
        &self,
        client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
        _opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        let key = SVGResourceClientKey::ForElement(client)?;
        self.gradient_map.borrow().get(&key).cloned()
    }

    /// layout_svg_resource_gradient.cc:174-180.
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        unsafe { child.as_ref() }.is_some_and(|child| {
            child.IsSVGResourceContainer() && child.RuntimeClass().IsSVGPaintServer()
        })
    }
}
impl Deref for LayoutSVGResourceGradient {
    type Target = LayoutSVGResourcePaintServer;
    fn deref(&self) -> &Self::Target {
        &self.server
    }
}
impl DerefMut for LayoutSVGResourceGradient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.server
    }
}
impl Traceable for LayoutSVGResourceGradient {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.server.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceGradient {
    fn AllowFrom(object: &LayoutObject) -> bool {
        matches!(
            object.RuntimeClass(),
            LayoutObjectClass::SvgResourceLinearGradient
                | LayoutObjectClass::SvgResourceRadialGradient
        )
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceGradient, server) == 0);
