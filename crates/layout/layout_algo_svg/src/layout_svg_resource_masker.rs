//! LayoutSVGResourceMasker. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_masker.{h,cc}.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::{
    kPaintInvalidation, kPaintPropertiesInvalidation, LayoutSVGResourceContainer,
};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::{SvgClipResourceVersion, SvgMaskGraph};
use std::cell::{Cell, RefCell};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
#[repr(C)]
pub struct LayoutSVGResourceMasker {
    resource: LayoutSVGResourceContainer,
    // cached_paint_record_ (masker.h:61): the mask content recorded from this
    // resource's children, shared with every client by `Arc`. Filled after
    // SVGResources::GetMasker ran FindCycle.
    cached_paint_record: RefCell<Option<Arc<SvgMaskGraph>>>,
    // The document resource revision `cached_paint_record` was built under
    // (see svg_clip_content::ResourceRevision).
    cached_revision: Cell<Option<SvgClipResourceVersion>>,
}
impl LayoutSVGResourceMasker {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceMasker);
        Self {
            resource,
            cached_paint_record: RefCell::new(None),
            cached_revision: Cell::new(None),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceMasker"
    }

    /// layout_svg_resource_masker.cc:40-45.
    pub fn RemoveAllClientsFromCache(&self) {
        self.cached_paint_record.borrow_mut().take();
        self.cached_revision.set(None);
        self.MarkAllClientsForInvalidation(kPaintPropertiesInvalidation | kPaintInvalidation);
    }

    /// CreatePaintRecord (layout_svg_resource_masker.cc:47-73) for `client`
    /// masked over `reference_box`, recorded once from this resource's
    /// children and shared by `Arc`. The record does not depend on the
    /// client: the units and x/y/width/height stay semantic until PrePaint
    /// resolves them against the reference box (ResourceBoundingBox). The
    /// caller resolved this masker through `SVGResources::GetMasker`, which
    /// ran FindCycle; only then may the cache be borrowed mutably.
    pub fn CreatePaintRecord(
        &self,
        _client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgMaskGraph>> {
        let object: &LayoutObject = self;
        let revision = crate::svg_clip_content::ResourceRevision(object);
        if self.cached_revision.get() == revision {
            if let Some(record) = self.cached_paint_record.borrow().as_ref() {
                return Some(record.clone());
            }
        }
        // Recording resolves the content's paint servers through their own
        // SVGResources (re-entering other resources' caches), so no cache of
        // this masker is borrowed while it runs.
        let record = Arc::new(crate::svg_clip_content::BuildMaskContent(object));
        *self.cached_paint_record.borrow_mut() = Some(record.clone());
        self.cached_revision.set(revision);
        Some(record)
    }

    /// LayoutSVGResourceContainer::StyleDidChange for the masker. Chromium's
    /// SVGMaskPainter reads `masker.StyleRef().MaskType()` at paint
    /// (svg_mask_painter.cc); the recorded payload carries it as its mode,
    /// so a mask-type change drops the record and invalidates the clients.
    pub fn StyleDidChange(
        &self,
        old_style: *const layout_style::style::computed_style::ComputedStyle,
        new_style: &layout_style::style::computed_style::ComputedStyle,
    ) {
        self.ResourceStyleDidChange(old_style.is_null());
        if unsafe { old_style.as_ref() }.is_some_and(|old| old.MaskType() != new_style.MaskType()) {
            self.RemoveAllClientsFromCache();
        }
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
