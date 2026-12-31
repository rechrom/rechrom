//! LayoutSVGResourceFilter. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_filter.{h,cc}, with the per-client
//! filter data of SVGElementResourceClient (core/layout/svg/svg_resources.cc:
//! UpdateFilterData / InvalidateFilterData).
#![allow(non_snake_case)]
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
    // SVGFilterBuilder::BuildGraph's client-independent part: the graph of
    // this <filter> element and its primitive children, built once from the
    // live DOM attributes and computed styles (svg_filter_builder.rs) and
    // dropped by RemoveAllClientsFromCache.
    graph: RefCell<Option<Arc<SvgFilterGraph>>>,
    // Blink keeps each client's built filter on its SVGElementResourceClient
    // (filter_data_, svg_resources.h) and drops it through
    // InvalidateFilterData. Rechrom keys it by client here, shared by `Arc`;
    // filled after SVGResources::GetFilter ran FindCycle. A client whose
    // style supplies no FillPaint / StrokePaint input shares `graph`.
    filter_data: RefCell<HashMap<SVGResourceClientKey, Arc<SvgFilterGraph>>>,
}
impl LayoutSVGResourceFilter {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceFilter);
        Self {
            resource,
            graph: RefCell::new(None),
            filter_data: RefCell::new(HashMap::new()),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceFilter"
    }

    /// layout_svg_resource_filter.cc RemoveAllClientsFromCache, plus the
    /// filter data this resource holds (every client's
    /// InvalidateFilterData).
    pub fn RemoveAllClientsFromCache(&self) {
        self.graph.borrow_mut().take();
        self.filter_data.borrow_mut().clear();
        self.MarkAllClientsForInvalidation(kPaintInvalidation | kFilterCacheInvalidation);
    }

    /// SVGResource::RemoveClient's cache clear for the filter data held per
    /// client here (SVGElementResourceClient::InvalidateFilterData).
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        self.filter_data.borrow_mut().remove(&client).is_some()
    }

    /// SVGFilterElement::PrimitiveAttributeChanged / InvalidateFilterChain
    /// (svg_filter_element.cc:105-121) for this filter: the filter element,
    /// a primitive or a primitive's child changed an attribute, its children
    /// or its computed style. Filter primitives have no LayoutObject here,
    /// so the DOM routes them to the filter (SVGFilterPrimitiveStandardAttributes::
    /// Invalidate / PrimitiveAttributeChanged,
    /// svg_filter_primitive_standard_attributes.cc:184-201). Chromium keeps
    /// the built filter on each client and LocalSVGResource::
    /// NotifyContentChanged / NotifyFilterPrimitiveChanged reach every
    /// client directly; here the graph and the per-client data live on this
    /// container, so both are dropped, then the clients are notified
    /// without the completed-invalidation mask, as NotifyContentChanged is.
    pub fn PrimitiveAttributeChanged(&self) {
        self.graph.borrow_mut().take();
        self.filter_data.borrow_mut().clear();
        self.NotifyContentChangedIfActive();
    }

    /// The client-independent filter graph, built on first use. It carries
    /// this element's SVGViewportResolver viewport, against which
    /// LayoutSVGResourceContainer::ResolveRectangle resolves userSpaceOnUse
    /// percentages when the client's FilterEffectBuilder has no viewport
    /// (layout_svg_resource_container.cc:124-131).
    fn Graph(&self) -> Option<Arc<SvgFilterGraph>> {
        if let Some(graph) = self.graph.borrow().as_ref() {
            return Some(graph.clone());
        }
        let node = self.GetNode()?;
        let object: &LayoutObject = self;
        let viewport = crate::svg_viewport::ResolveViewport(object);
        let graph = Arc::new(crate::svg_filter_builder::BuildFilterGraph(
            node, object, viewport,
        ));
        *self.graph.borrow_mut() = Some(graph.clone());
        Some(graph)
    }

    /// SVGElementResourceClient::UpdateFilterData
    /// (core/layout/svg/svg_resources.cc): the filter `client` applies,
    /// shared by `Arc`. The caller resolved this filter through
    /// `SVGResources::GetFilter`, which ran FindCycle. The graph's regions
    /// are resolved against the reference box by its reader
    /// (`svg_filter_geometry`), so the data does not depend on it.
    pub fn FilterData(
        &self,
        client: &LayoutObject,
        _reference_box: gfx::RectF,
    ) -> Option<Arc<SvgFilterGraph>> {
        let key = SVGResourceClientKey::ForElement(client)?;
        // The FillPaint / StrokePaint inputs are the client's fill and
        // stroke (FilterEffectBuilder). A changed client style replaces the
        // client's entry; the filter graph itself stays.
        let style = client.StyleRef();
        let fill = layout_style_paint::style_paint_values::SvgFill(style);
        let stroke = layout_style_paint::style_paint_values::SvgStroke(style);
        if let Some(data) = self.filter_data.borrow().get(&key) {
            if data.fill_paint == fill && data.stroke_paint == stroke {
                return Some(data.clone());
            }
        }
        // The filter is consumed: a later change must notify the clients
        // again (completed_invalidations_mask_).
        self.ClearInvalidationMask();
        let graph = self.Graph()?;
        let data = if fill.is_none() && stroke.is_none() {
            graph
        } else {
            let mut data = SvgFilterGraph::clone(&graph);
            data.fill_paint = fill;
            data.stroke_paint = stroke;
            Arc::new(data)
        };
        self.filter_data.borrow_mut().insert(key, data.clone());
        Some(data)
    }

    /// LayoutSVGResourceFilter has no UpdateSVGLayout of its own; this is
    /// LayoutSVGResourceContainer::UpdateSVGLayout
    /// (layout_svg_resource_container.cc:73-92), whose viewport-change
    /// invalidation drops the filter data above.
    ///
    /// Chromium resolves the `<filter>` element's viewport each time a
    /// client builds its filter (ResolveRectangle reads
    /// SVGViewportResolver::ResolveViewport at build time). The graph here
    /// keeps that viewport, so a changed viewport drops the graph and every
    /// client's data and invalidates the clients, as the viewport-dependence
    /// branch of UpdateSVGLayout does (RemoveAllClientsFromCache).
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        let result = self.resource.UpdateSVGLayout(info);
        let stale = self.graph.borrow().as_ref().is_some_and(|graph| {
            let object: &LayoutObject = self;
            let viewport = crate::svg_viewport::ResolveViewport(object);
            graph.viewport.width != f64::from(viewport.width())
                || graph.viewport.height != f64::from(viewport.height())
        });
        if stale {
            self.RemoveAllClientsFromCache();
        }
        result
    }

    /// layout_svg_resource_filter.cc IsChildAllowed: only SVGFilterPrimitive
    /// LayoutObjects. Filter primitives are read from the DOM by
    /// SVGFilterBuilder (svg_filter_builder.rs); there is no represented
    /// LayoutSVGFilterPrimitive class to attach here.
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
