// LayoutSVGResourceClipper -> LayoutSVGResourceContainer ->
// LayoutSVGHiddenContainer. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// core/layout/svg/layout_svg_resource_clipper.{h,cc}.
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::SvgClipPathGraph;

use crate::layout_svg_resource_container::{
    kClipCacheInvalidation, kPaintInvalidation, LayoutSVGResourceContainer,
};

#[repr(C)]
pub struct LayoutSVGResourceClipper {
    resource: LayoutSVGResourceContainer,
    // cached_paint_record_ / clip_content_path_ (clipper.h:74-83): the clip
    // content built for this resource, shared with every client by `Arc`.
    // Filled by ClipContent after SVGResources::GetClipper ran FindCycle.
    cached_content: RefCell<Option<Arc<SvgClipPathGraph>>>,
}
impl LayoutSVGResourceClipper {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceClipper);
        Self {
            resource,
            cached_content: RefCell::new(None),
        }
    }
    /// core/layout/svg/layout_svg_resource_clipper.cc:230-235. Read the
    /// live element metadata, never a synthesized clip graph.
    pub fn UsesObjectBoundingBoxUnits(&self) -> bool {
        // To<SVGClipPathElement>(GetNode())->clipPathUnits()->CurrentEnumValue()
        // == kSvgUnitTypeObjectboundingbox.
        let node = self
            .GetNode()
            .filter(|node| node.IsSVGElement() && node.LocalName() == "clipPath")
            .expect("clipper requires SVGClipPathElement metadata");
        node.FastGetAttribute("clipPathUnits") == Some("objectBoundingBox")
    }
    pub fn ElementTransformIncludingMotion(
        &self,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        crate::svg_viewport::LocalTransform(self)
    }
    /// core/layout/svg/layout_svg_resource_clipper.cc:237-247.
    pub fn CalculateClipTransform(
        &self,
        reference: foundation::gfx::RectF,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        let mut transform = self.ElementTransformIncludingMotion();
        if self.UsesObjectBoundingBoxUnits() {
            transform.Translate(reference.x() as f64, reference.y() as f64);
            transform.Scale(reference.width() as f64, reference.height() as f64);
        }
        transform
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceClipper"
    }

    /// layout_svg_resource_clipper.cc:122-129.
    pub fn RemoveAllClientsFromCache(&self) {
        self.cached_content.borrow_mut().take();
        self.MarkAllClientsForInvalidation(kClipCacheInvalidation | kPaintInvalidation);
    }

    /// The clip content (AsPath / CreatePaintRecord,
    /// layout_svg_resource_clipper.cc:131-228) for a client whose clip
    /// reference box is `reference_box`, shared by `Arc` from this resource.
    /// The caller resolved this clipper through `SVGResources::GetClipper`,
    /// which ran FindCycle; only then may the cache be borrowed mutably.
    ///
    /// Phase LD R0: returns the document clip graph the DOM built for this
    /// element (the copy path R2 deletes); R1 builds it here.
    pub fn ClipContent(
        &self,
        _reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgClipPathGraph>> {
        if let Some(content) = self.cached_content.borrow().as_ref() {
            return Some(content.clone());
        }
        let node_id = self.GetNode()?.Id();
        self.AttachedStyleResources()?
            .svg_clip_resources
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.target_node_id == node_id)?
            .graph
            .clone()
    }
}
impl Deref for LayoutSVGResourceClipper {
    type Target = LayoutSVGResourceContainer;
    fn deref(&self) -> &Self::Target {
        &self.resource
    }
}
impl DerefMut for LayoutSVGResourceClipper {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.resource
    }
}
impl Traceable for LayoutSVGResourceClipper {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.resource.Trace(visitor);
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceClipper {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourceClipper
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceClipper, resource) == 0);
