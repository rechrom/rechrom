// LayoutSVGResourceClipper -> LayoutSVGResourceContainer ->
// LayoutSVGHiddenContainer. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// core/layout/svg/layout_svg_resource_clipper.{h,cc}.
#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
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
    // clip_content_path_ / cached_paint_record_ (clipper.h:74-83): the clip
    // content built from this resource's children, shared with every client
    // by `Arc`. It does not depend on the client: percentage lengths stay
    // unresolved until PrePaint knows the reference viewport. Filled by
    // ClipContent after SVGResources::GetClipper ran FindCycle.
    cached_content: RefCell<Option<Arc<SvgClipPathGraph>>>,
    // local_clip_bounds_ (clipper.h:85): empty until CalculateLocalClipBounds.
    local_clip_bounds: Cell<foundation::gfx::RectF>,
}
impl LayoutSVGResourceClipper {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceClipper);
        Self {
            resource,
            cached_content: RefCell::new(None),
            local_clip_bounds: Cell::new(foundation::gfx::RectF::default()),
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
        self.local_clip_bounds.set(foundation::gfx::RectF::default());
        self.MarkAllClientsForInvalidation(kClipCacheInvalidation | kPaintInvalidation);
    }

    /// The clip content (AsPath / CreatePaintRecord,
    /// layout_svg_resource_clipper.cc:131-213) for a client whose clip
    /// reference box is `reference_box`, built once from this resource's
    /// children and shared by `Arc`. The caller resolved this clipper
    /// through `SVGResources::GetClipper`, which ran FindCycle; only then may
    /// the cache be borrowed mutably.
    pub fn ClipContent(
        &self,
        _reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgClipPathGraph>> {
        // The cache lives until RemoveAllClientsFromCache: the routed SVG
        // resource invalidations of this clipPath, its children (attributes,
        // style, text) and their use / textPath targets reach it
        // (SVGClipPathElement::SvgAttributeChanged / ChildrenChanged ->
        // InvalidateCache, svg_clip_path_element.cc:42-64;
        // LayoutSVGResourceContainer::InvalidateAncestorChainResources).
        if let Some(content) = self.cached_content.borrow().as_ref() {
            return Some(content.clone());
        }
        let object: &LayoutObject = self;
        // The content is consumed: a later change must notify the clients
        // again (completed_invalidations_mask_; Chromium clears it when the
        // resource relayouts, layout_svg_resource_container.cc:79, which a
        // DOM-routed change does not force here).
        self.ClearInvalidationMask();
        // The build reads only this resource's children; no cache of this
        // clipper is borrowed while it runs.
        let content = Arc::new(crate::svg_clip_content::BuildClipContent(object));
        *self.cached_content.borrow_mut() = Some(content.clone());
        Some(content)
    }

    /// ResourceBoundingBox (layout_svg_resource_clipper.cc:288-296).
    pub fn ResourceBoundingBox(&self, reference_box: foundation::gfx::RectF) -> foundation::gfx::RectF {
        if self.local_clip_bounds.get().IsEmpty() {
            let object: &LayoutObject = self;
            self.local_clip_bounds
                .set(crate::svg_clip_content::CalculateLocalClipBounds(object));
        }
        self.CalculateClipTransform(reference_box)
            .MapRect(self.local_clip_bounds.get())
    }

    /// LayoutSVGResourceClipper::StyleDidChange
    /// (layout_svg_resource_clipper.cc:311-320), after
    /// LayoutSVGResourceContainer::StyleDidChange.
    pub fn StyleDidChange(
        &self,
        difference: layout_style::style::style_difference::StyleDifference,
        old_style_is_null: bool,
    ) {
        self.ResourceStyleDidChange(old_style_is_null);
        if difference.transform_changed() {
            // MarkAllClientsForInvalidation(kClipCacheInvalidation |
            // kPaintInvalidation). The content payload also carries the
            // element transform (Chromium applies CalculateClipTransform at
            // paint), so the cached content is dropped with it.
            self.RemoveAllClientsFromCache();
        }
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
