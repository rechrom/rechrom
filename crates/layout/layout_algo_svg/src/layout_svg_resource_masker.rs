//! LayoutSVGResourceMasker. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_masker.{h,cc}.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::{
    kPaintInvalidation, kPaintPropertiesInvalidation, LayoutSVGResourceContainer,
};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::SvgMaskGraph;
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
#[repr(C)]
pub struct LayoutSVGResourceMasker {
    resource: LayoutSVGResourceContainer,
    // cached_paint_record_ (masker.h:61): the mask content, shared with every
    // client by `Arc`. Filled after SVGResources::GetMasker ran FindCycle.
    cached_paint_record: RefCell<Option<Arc<SvgMaskGraph>>>,
}
impl LayoutSVGResourceMasker {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceMasker);
        Self {
            resource,
            cached_paint_record: RefCell::new(None),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceMasker"
    }

    /// layout_svg_resource_masker.cc:40-45.
    pub fn RemoveAllClientsFromCache(&self) {
        self.cached_paint_record.borrow_mut().take();
        self.MarkAllClientsForInvalidation(kPaintPropertiesInvalidation | kPaintInvalidation);
    }

    /// CreatePaintRecord (layout_svg_resource_masker.cc:47-80) for `client`
    /// masked over `reference_box`, shared by `Arc` from this resource. The
    /// caller resolved this masker through `SVGResources::GetMasker`, which
    /// ran FindCycle; only then may the cache be borrowed mutably.
    ///
    /// Phase LD R0: returns the mask graph Style resolved for this element
    /// (the copy path R2 deletes); R1 builds it here.
    pub fn CreatePaintRecord(
        &self,
        _client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgMaskGraph>> {
        if let Some(record) = self.cached_paint_record.borrow().as_ref() {
            return Some(record.clone());
        }
        let node_id = self.GetNode()?.Id();
        self.AttachedStyleResources()?
            .svg_clip_resources
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.target_node_id == node_id)?
            .mask_graph
            .clone()
    }
}
impl Deref for LayoutSVGResourceMasker {
    type Target = LayoutSVGResourceContainer;
    fn deref(&self) -> &Self::Target {
        &self.resource
    }
}
impl DerefMut for LayoutSVGResourceMasker {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.resource
    }
}
impl Traceable for LayoutSVGResourceMasker {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.resource.Trace(visitor);
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceMasker {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourceMasker
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceMasker, resource) == 0);
