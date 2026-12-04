//! Live SVG resource access for painters and PrePaint.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. Blink's painters read
//! SVG resources from the painted LayoutObject: SVGObjectPainter /
//! SVGShapePainter call `GetSVGResourceAsType<LayoutSVGResourcePaintServer>`
//! and `LayoutSVGResourcePaintServer::ApplyShader`
//! (core/paint/svg_object_painter.cc, svg_shape_painter.cc), ClipPathClipper
//! reads the LayoutSVGResourceClipper (core/paint/clip_path_clipper.cc),
//! SVGMaskPainter the LayoutSVGResourceMasker and
//! SVGElementResourceClient::UpdateFilterData the LayoutSVGResourceFilter
//! (core/layout/svg/svg_resources.cc). Each accessor here resolves the
//! occurrence's live ComputedStyle reference against the client's TreeScope
//! through the installed `SvgResourceHooks` and returns the resource
//! container's own payload, shared by `Arc`.
//!
//! A reference whose container is missing, of the wrong kind or without
//! content returns None: no resource, as in Chromium.
#![allow(non_snake_case)]

use std::sync::Arc;

use super::FragmentPaintData;
use crate::internal::layout_object::LayoutObject;
use crate::internal::paint_input::{PaintShader, SvgClipPathGraph, SvgFilterGraph, SvgMaskGraph};
use crate::internal::svg_resource_hooks::{
    SvgMarkerSlot, SvgPaintSlot, SvgResourceHooks, SvgResourceHooksFor,
};
use layout_style::style::filter_operation::ReferenceFilterOperation;
use layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation;
use layout_style::style::style_mask_source_image::StyleMaskSourceImage;

/// The painted occurrence's SVG resource client: its LayoutObject and the
/// installed resource hooks, borrowed for one paint.
#[derive(Clone, Copy)]
pub struct SvgResourceAccess<'a> {
    client: &'a LayoutObject,
    hooks: SvgResourceHooks,
}

impl FragmentPaintData {
    /// SVGResources for this occurrence's LayoutObject (the resource
    /// client). None for a fragment without a source LayoutObject or when
    /// SVG is not assembled.
    pub fn SvgResources(&self) -> Option<SvgResourceAccess<'_>> {
        let client = self.GetLayoutObject()?;
        Some(SvgResourceAccess {
            client,
            hooks: SvgResourceHooksFor(client)?,
        })
    }
}

impl<'a> super::SvgTextDecorationSource<'a> {
    /// SVGResources of the decorating LayoutObject, whose `fill` / `stroke`
    /// paint servers paint an SVG text decoration
    /// (SvgTextPaintState::TextDecorationObject, core/paint/text_painter.cc:743-787).
    pub fn SvgResources(&self) -> Option<SvgResourceAccess<'a>> {
        Some(SvgResourceAccess {
            client: self.object,
            hooks: SvgResourceHooksFor(self.object)?,
        })
    }
}

impl<'a> SvgResourceAccess<'a> {
    /// The client LayoutObject (SVGResources::GetClient's element).
    pub fn Client(&self) -> &'a LayoutObject {
        self.client
    }

    /// `fill: url()` shader (LayoutSVGResourcePaintServer::ApplyShader).
    pub fn FillShader(
        &self,
        reference_box: foundation::gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        (self.hooks.paint_server_shader)(self.client, SvgPaintSlot::kFill, reference_box, opacity)
    }

    /// `stroke: url()` shader (LayoutSVGResourcePaintServer::ApplyShader).
    pub fn StrokeShader(
        &self,
        reference_box: foundation::gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<PaintShader>> {
        (self.hooks.paint_server_shader)(self.client, SvgPaintSlot::kStroke, reference_box, opacity)
    }

    /// The LayoutSVGResourceMarker for one `marker-*` reference, borrowed
    /// from the resident LayoutObject tree.
    pub fn Marker(&self, slot: SvgMarkerSlot) -> Option<&'a LayoutObject> {
        unsafe { (self.hooks.marker)(self.client, slot).as_ref() }
    }

    /// LayoutSVGResourceClipper content for `clip-path: url()`.
    pub fn ClipPathContent(
        &self,
        reference: &ReferenceClipPathOperation,
        reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgClipPathGraph>> {
        (self.hooks.clip_path_content)(self.client, reference, reference_box)
    }

    /// LayoutSVGResourceMasker content for one local mask-image layer.
    pub fn MaskContent(
        &self,
        mask: &StyleMaskSourceImage,
        reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgMaskGraph>> {
        (self.hooks.mask_content)(self.client, mask, reference_box)
    }

    /// LayoutSVGResourceFilter data for one `filter: url()` operation.
    pub fn FilterData(
        &self,
        reference: &ReferenceFilterOperation,
        reference_box: foundation::gfx::RectF,
    ) -> Option<Arc<SvgFilterGraph>> {
        (self.hooks.filter_data)(self.client, reference, reference_box)
    }
}

impl super::PaintProperties {
    /// SVGResources of an SVG inline text's decorating object
    /// (SvgTextPaintState::TextDecorationObject, text_painter.cc:743-764):
    /// the nearest ancestor whose style (its ::first-line style when
    /// `fragment_style` is the text's first-line variant) declares a
    /// decoration. Its LayoutSVGResourcePaintServers supply the decoration's
    /// `url()` fill and stroke (text_painter.cc:766-787 →
    /// SVGObjectPainter::PreparePaint). None for non-SVG text, when no
    /// ancestor declares a decoration, or when SVG is not assembled.
    pub fn SvgTextDecorationResources(
        &self,
        fragment_style: &layout_style::style::computed_style::ComputedStyle,
    ) -> Option<SvgResourceAccess<'_>> {
        let client = SvgTextDecorationObject(self.SourceObject()?, fragment_style)?;
        Some(SvgResourceAccess {
            client,
            hooks: SvgResourceHooksFor(client)?,
        })
    }
}

/// SvgTextPaintState::TextDecorationObject (text_painter.cc:743-764): the
/// decorating ancestor of an SVG inline text, borrowed from the resident
/// LayoutObject tree.
fn SvgTextDecorationObject<'a>(
    object: &'a LayoutObject,
    effective_style: &layout_style::style::computed_style::ComputedStyle,
) -> Option<&'a LayoutObject> {
    if !object.IsSVGInlineText() {
        return None;
    }
    let use_first_line = !std::ptr::eq(effective_style, object.StyleRef());
    let mut result = object.Parent();
    while !result.is_null() {
        let ancestor: &'a LayoutObject = unsafe { &*result };
        let style = if use_first_line {
            ancestor.FirstLineStyleRef()
        } else {
            ancestor.StyleRef()
        };
        if style.GetTextDecorationLine() != foundation::TextDecorationLine::kNone {
            return Some(ancestor);
        }
        result = ancestor.Parent();
    }
    None
}
