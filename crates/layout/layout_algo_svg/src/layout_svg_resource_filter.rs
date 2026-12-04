//! LayoutSVGResourceFilter. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_filter.{h,cc}.
#![allow(non_snake_case)]
use crate::layout_svg_hidden_container::LayoutSVGHiddenContainer;
use crate::layout_svg_resource_container::{
    kFilterCacheInvalidation, kPaintInvalidation, LayoutSVGResourceContainer,
    SVGResourceClientKey,
};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::paint_input::SvgFilterGraph;
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_style::style::computed_style::ComputedStyle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

#[repr(C)]
pub struct LayoutSVGResourceFilter {
    resource: LayoutSVGResourceContainer,
    // Blink keeps each client's built filter on its SVGElementResourceClient
    // (filter_data_, svg_resources.h:93-111) and drops it through
    // InvalidateFilterData. Rechrom keys it by client here, shared by `Arc`;
    // filled after SVGResources::GetFilter ran FindCycle.
    filter_data: RefCell<HashMap<SVGResourceClientKey, Arc<SvgFilterGraph>>>,
}
impl LayoutSVGResourceFilter {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceFilter);
        Self {
            resource,
            filter_data: RefCell::new(HashMap::new()),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceFilter"
    }

    /// layout_svg_resource_filter.cc:44-47, plus this resource's per-client
    /// filter data (SVGElementResourceClient::InvalidateFilterData).
    pub fn RemoveAllClientsFromCache(&self) {
        self.filter_data.borrow_mut().clear();
        self.MarkAllClientsForInvalidation(kPaintInvalidation | kFilterCacheInvalidation);
    }

    /// SVGResource::RemoveClient's cache clear for the filter data held per
    /// client here (svg_resources.cc ClearEffects).
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        self.filter_data.borrow_mut().remove(&client).is_some()
    }

    /// SVGElementResourceClient::UpdateFilterData
    /// (core/layout/svg/svg_resources.cc): the filter `client` applies over
    /// `reference_box`, shared by `Arc`. The caller resolved this filter
    /// through `SVGResources::GetFilter`, which ran FindCycle.
    ///
    /// Phase LD R0: None; Paint binds the graph the DOM built
    /// (`StyleResourceData::svg_filter_graphs`, the copy path R2 deletes).
    /// R1 builds it here and caches it in `filter_data`.
    pub fn FilterData(
        &self,
        client: &LayoutObject,
        _reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgFilterGraph>> {
        let key = SVGResourceClientKey::ForElement(client)?;
        self.filter_data.borrow().get(&key).cloned()
    }

    /// LayoutSVGResourceContainer::UpdateSVGLayout. Phase LD R0 keeps the
    /// hidden-container layout without the viewport-change client
    /// invalidation (`LayoutSVGResourceContainer::UpdateSVGLayout`), which
    /// R1 enables together with the filter data cache.
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        let hidden: &mut LayoutSVGHiddenContainer = &mut self.resource;
        hidden.UpdateSVGLayout(info)
    }

    /// layout_svg_resource_filter.cc:38-42: only SVGFilterPrimitive
    /// LayoutObjects. Filter primitives use the DOM-built Filter graph; there
    /// is no represented LayoutSVGFilterPrimitive class to attach here.
    pub fn IsChildAllowed(&self, _child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        false
    }

    /// LayoutSVGContainer::LocalToSVGParentTransform: a filter has no
    /// transform of its own.
    pub fn LocalToSVGParentTransform(
        &self,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        Default::default()
    }
}
impl Deref for LayoutSVGResourceFilter {
    type Target = LayoutSVGResourceContainer;
    fn deref(&self) -> &Self::Target {
        &self.resource
    }
}
impl DerefMut for LayoutSVGResourceFilter {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.resource
    }
}
impl Traceable for LayoutSVGResourceFilter {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.resource.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceFilter {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourceFilter
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceFilter, resource) == 0);
