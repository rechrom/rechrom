//! LayoutSVGResourcePattern. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_pattern.{h,cc}.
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
pub struct LayoutSVGResourcePattern {
    server: LayoutSVGResourcePaintServer,
    // pattern_map_ (pattern.h:89-91): the per-client pattern, shared by
    // `Arc`. Filled after SVGResources::GetPaintServer ran FindCycle.
    pattern_map: RefCell<HashMap<SVGResourceClientKey, Arc<PaintShader>>>,
}
impl LayoutSVGResourcePattern {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        Self {
            server: LayoutSVGResourcePaintServer::new(element, LayoutObjectClass::SvgResourcePattern),
            pattern_map: RefCell::new(HashMap::new()),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourcePattern"
    }

    /// layout_svg_resource_pattern.cc:62-68. SVGPatternElement::
    /// InvalidateDependentPatterns is the DOM's href-chain invalidation; the
    /// document resource owner still runs it.
    pub fn RemoveAllClientsFromCache(&self) {
        self.pattern_map.borrow_mut().clear();
        self.MarkAllClientsForInvalidation(kPaintInvalidation);
    }

    /// layout_svg_resource_pattern.cc:91-100.
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        self.pattern_map.borrow_mut().remove(&client).is_some()
    }

    /// ApplyShader (layout_svg_resource_pattern.cc:185-222): the pattern
    /// for `client` over `reference_box`.
    ///
    /// Phase LD R0: None; painters read the paint server Style resolved
    /// (`DocumentStyleResources()`, the copy path R2 deletes). R1 builds
    /// BuildPatternData here and caches it in `pattern_map`.
    pub fn ShaderFor(
        &self,
        client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
        _opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        let key = SVGResourceClientKey::ForElement(client)?;
        self.pattern_map.borrow().get(&key).cloned()
    }

    /// LayoutSVGContainer::IsChildAllowed (pattern content is ordinary SVG).
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        unsafe { child.as_ref() }.is_some_and(|child| {
            child.IsSVG() && !child.IsSVGInline() && !child.IsSVGInlineText() && !child.IsSVGRoot()
        })
    }
}
impl Deref for LayoutSVGResourcePattern {
    type Target = LayoutSVGResourcePaintServer;
    fn deref(&self) -> &Self::Target {
        &self.server
    }
}
impl DerefMut for LayoutSVGResourcePattern {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.server
    }
}
impl Traceable for LayoutSVGResourcePattern {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.server.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourcePattern {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourcePattern
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourcePattern, server) == 0);
