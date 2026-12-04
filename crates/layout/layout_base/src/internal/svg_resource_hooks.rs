//! SVG resource access for base readers.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/layout/svg/svg_resources.{h,cc} (SVGResources::GetClient,
//! UpdateEffects/UpdatePaints/UpdateMarkers, ClearEffects/ClearPaints/
//! ClearMarkers) and core/layout/svg/layout_svg_resource_container.h:177-198
//! (GetSVGResourceAsType). The LayoutSVGResource* classes live in
//! `layout_algo_svg`, which `layout_base` (fragment_tree.rs, the fragment
//! property export) cannot name, as Blink's core/layout calls them directly
//! inside one target. `layout_algo_svg::registration::Register` fills this
//! record; base code reads it through the object's own factory set
//! (`LayoutObject::FactorySet()`), like `TableObjectVirtuals` and
//! `GridObjectVirtuals`. Every entry is required once installed.
//!
//! Each entry borrows the client LayoutObject and its live ComputedStyle;
//! the resource is resolved from the client's TreeScope at the call, never
//! from a stored copy. Payloads are the `paint_input_types` display values,
//! shared by `Arc` from the resource container's own cache.
#![allow(non_snake_case)]

use std::sync::Arc;

use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::filter_operation::ReferenceFilterOperation;
use layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation;
use layout_style::style::style_mask_source_image::StyleMaskSourceImage;

use super::layout_object::LayoutObject;
use super::paint_input::{PaintShader, SvgClipPathGraph, SvgFilterGraph, SvgMaskGraph};

/// The Document's SVGTreeScopeResources vocabulary (dom_node
/// svg_tree_scope_resources): client identities registered on a
/// `(TreeScope, id)` LocalSVGResource, and the pending invalidations the
/// DOM routes to the resource LayoutObjects.
pub use dom_node::persistent_document::{
    SVGResourceClient, SVGResourceClientKind, SVGResourceInvalidation,
};
/// The Document that owns the SVGTreeScopeResources registry.
pub use dom_node::PersistentDocument as SVGResourceDocument;

/// Which `SVGPaint` of the client style a paint server is resolved for
/// (ComputedStyle::FillPaint / StrokePaint).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SvgPaintSlot {
    kFill,
    kStroke,
}

/// Which `marker-*` reference of the client style (ComputedStyle::
/// MarkerStartResource / MarkerMidResource / MarkerEndResource).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SvgMarkerSlot {
    kStart,
    kMid,
    kEnd,
}

/// The installed SVG resource entry points (see the module comment).
#[derive(Clone, Copy)]
pub struct SvgResourceHooks {
    /// SVGResources::UpdateEffects + UpdatePaints + UpdateMarkers
    /// (svg_resources.cc): register the client with every resource its new
    /// style references and unregister it from the old style's resources
    /// (StyleSVGResource::AddClient / RemoveClient, core/svg/svg_resource.cc
    /// 38-56), and PaintLayer::UpdateFilters / UpdateClipPath plus the mask
    /// observers of StyleMaskSourceImage::AddClient for a non-SVG client.
    /// Called from LayoutObject::SetStyle after StyleDidChange for every
    /// element LayoutObject; registers on the id's `(TreeScope, id)`.
    pub client_style_did_change: fn(&LayoutObject, *const ComputedStyle, &ComputedStyle),
    /// SVGResources::ClearEffects + ClearPaints + ClearMarkers before the
    /// client LayoutObject is destroyed or its style reset, and for a
    /// resource container LayoutSVGResourceContainer::WillBeDestroyed
    /// (layout_svg_resource_container.cc:189-194). Called from
    /// LayoutObject::Destroy and ResetStyle.
    pub client_will_be_destroyed: fn(&LayoutObject),
    /// Document::InvalidatePendingSVGResources (core/dom/document.cc:
    /// 3279-3285) for one pending entry the DOM scheduled: the resource
    /// LayoutObject's InvalidateCache / RemoveAllClientsFromCache /
    /// PrimitiveAttributeChanged, or LocalSVGResource::TargetChanged. Returns
    /// whether a LayoutObject took it.
    pub resource_invalidation: fn(&SVGResourceDocument, &SVGResourceInvalidation) -> bool,
    /// LayoutSVGResourceClipper content for the client's `clip-path: url()`
    /// (GetSVGResourceAsType<LayoutSVGResourceClipper>, clipper.h:96-111),
    /// resolved against `reference_box`. None when the resource is missing,
    /// of another class, in a cycle, or not built yet.
    pub clip_path_content:
        fn(&LayoutObject, &ReferenceClipPathOperation, foundation::gfx::RectF) -> Option<Arc<SvgClipPathGraph>>,
    /// LayoutSVGResourceMasker content for one local mask-image layer
    /// (StyleMaskSourceImage::GetSVGResource, ImageObserver client identity).
    pub mask_content:
        fn(&LayoutObject, &StyleMaskSourceImage, foundation::gfx::RectF) -> Option<Arc<SvgMaskGraph>>,
    /// The LayoutSVGResourceClipper itself for the client's `clip-path:
    /// url()` (GetSVGResourceAsType<LayoutSVGResourceClipper>); null when
    /// absent. PrePaint reads the container's own identity and viewport
    /// (ClipPathClipper resolves the clipPath content in the resource
    /// element's SVGLengthContext).
    pub clip_path_resource: fn(&LayoutObject, &ReferenceClipPathOperation) -> *const LayoutObject,
    /// The LayoutSVGResourceMasker itself for one local mask-image layer;
    /// null when absent (SVGMaskPainter reads the resource's viewport).
    pub mask_resource: fn(&LayoutObject, &StyleMaskSourceImage) -> *const LayoutObject,
    /// LayoutSVGResourceFilter data for one `filter: url()` operation
    /// (SVGElementResourceClient::UpdateFilterData).
    pub filter_data:
        fn(&LayoutObject, &ReferenceFilterOperation, foundation::gfx::RectF) -> Option<Arc<SvgFilterGraph>>,
    /// LayoutSVGResourcePaintServer::ApplyShader for the client's fill or
    /// stroke `url()` (layout_svg_resource_paint_server.h:35-41).
    pub paint_server_shader:
        fn(&LayoutObject, SvgPaintSlot, foundation::gfx::RectF, f32) -> Option<Arc<PaintShader>>,
    /// The LayoutSVGResourceMarker for one `marker-*` reference
    /// (GetSVGResourceAsType<LayoutSVGResourceMarker>); null when absent.
    pub marker: fn(&LayoutObject, SvgMarkerSlot) -> *const LayoutObject,
}

/// The hooks installed for `object`'s layout pass, if SVG is assembled.
pub fn SvgResourceHooksFor(object: &LayoutObject) -> Option<SvgResourceHooks> {
    unsafe { object.FactorySet().as_ref() }?.svg_resources
}
