// Translation of core/layout/svg/layout_svg_viewport_container.{h,cc} at
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
#![allow(non_snake_case)]
use crate::{
    layout_svg_group::LayoutSVGGroup, svg_container_layout::LayoutContainer, svg_viewport,
};
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::{ Traceable, Visitor};
use layout_base::fragment_tree::SvgViewportGeometry;
use layout_base::internal::layout_input::SvgViewportLength;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use std::ops::{Deref, DerefMut};

#[repr(C)]
pub struct LayoutSVGViewportContainer {
    container: LayoutSVGGroup,
    viewport: gfx::RectF,
    content_transform: AffineTransform,
    local_to_parent_transform: AffineTransform,
}
impl LayoutSVGViewportContainer {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let container = LayoutSVGGroup::new(element);
        container.SetRuntimeClass(LayoutObjectClass::SvgViewportContainer);
        Self {
            container,
            viewport: gfx::RectF::default(),
            content_transform: AffineTransform::default(),
            local_to_parent_transform: AffineTransform::default(),
        }
    }
    pub fn LocalSVGTransform(&self) -> AffineTransform {
        svg_viewport::LocalTransform(self)
    }
    pub fn Viewport(&self) -> gfx::RectF {
        self.viewport
    }
    pub fn LocalToSVGParentTransform(&self) -> AffineTransform {
        self.local_to_parent_transform
    }
    pub fn PaintGeometry(&self) -> SvgViewportGeometry {
        svg_viewport::Geometry(self, self.viewport, self.content_transform, true)
    }
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        // To<SVGSVGElement>(GetNode())'s x/y/width/height SVGLengths, with
        // SVGViewportContainerElement's initial values (0, 0, 100%, 100%).
        let node = self
            .GetNode()
            .filter(|node| node.IsSVGElement() && node.LocalName() == "svg")
            .expect("nested SVG viewport requires geometry input");
        let length = |name: &str, initial: SvgViewportLength| {
            use layout_base::internal::layout_input::SVGViewportLengthValue;
            node.SVGViewportLength(name).map_or(initial, |value| match value {
                SVGViewportLengthValue::kUserUnits(value) => SvgViewportLength::kUserUnits(value),
                SVGViewportLengthValue::kPercentage(value) => {
                    SvgViewportLength::kPercentage(value)
                }
                SVGViewportLengthValue::kUnsupported => SvgViewportLength::kUnsupported,
            })
        };
        let initial = layout_base::internal::layout_input::SvgViewportData::default();
        let input = layout_base::internal::layout_input::SvgViewportData {
            x: length("x", initial.x),
            y: length("y", initial.y),
            width: length("width", initial.width),
            height: length("height", initial.height),
        };
        let parent_size = svg_viewport::ResolveViewport(self);
        let old_viewport = self.viewport;
        let old_local_to_parent_transform = self.local_to_parent_transform;
        let resolve = |value: SvgViewportLength, dimension: f32| {
            let resolved = match value {
                SvgViewportLength::kUserUnits(value) => value,
                SvgViewportLength::kPercentage(value) => value * dimension as f64 / 100.0,
                SvgViewportLength::kUnsupported => svg_viewport::Unsupported(
                    "SVG viewport contextual/calculated or invalid length is not translated",
                ),
            };
            // SVGLengthContext clamps extreme CSS lengths. Until that branch
            // is translated, reject it rather than cast to infinity or publish
            // fragment geometry that disagrees with the SVG viewport.
            if !resolved.is_finite() || resolved.abs() > foundation::LayoutUnit::Max().ToDouble() {
                svg_viewport::Unsupported(
                    "SVG viewport length outside the supported finite LayoutUnit range",
                );
            }
            resolved as f32
        };
        self.viewport = gfx::RectF::new(
            gfx::PointF::new(
                resolve(input.x, parent_size.width()),
                resolve(input.y, parent_size.height()),
            ),
            gfx::SizeF::new(
                resolve(input.width, parent_size.width()),
                resolve(input.height, parent_size.height()),
            ),
        );
        self.content_transform = AffineTransform::new(
            1.0,
            0.0,
            0.0,
            1.0,
            self.viewport.x() as f64,
            self.viewport.y() as f64,
        );
        self.content_transform
            .PreConcat(svg_viewport::ViewBoxTransform(
                svg_viewport::ViewBox(self),
                self.viewport.size(),
            ));
        self.local_to_parent_transform = svg_viewport::LocalTransform(self);
        self.local_to_parent_transform
            .PreConcat(self.content_transform);
        // layout_svg_viewport_container.cc UpdateSVGLayout: a changed viewport
        // calls SetNeedsTransformUpdate, which LayoutSVGContainer implements
        // as SetNeedsPaintPropertyUpdate (layout_svg_container.h): the SVG
        // child Transform node reads LocalToSVGParentTransform
        // (PaintPropertyTreeBuilder::UpdateTransformForSVGChild). A style-only
        // x/y change reaches this layout through SetStyle, which marks no
        // paint property update of its own.
        if self.viewport != old_viewport
            || self.local_to_parent_transform != old_local_to_parent_transform
        {
            self.SetNeedsPaintPropertyUpdate();
        }
        // LayoutSVGViewportContainer::UpdateSVGLayout
        // (layout_svg_viewport_container.cc:42-65) establishes a new
        // viewport. Ancestor scale changes still reach its descendants
        // (layout_svg_container.cc:69-74).
        let child_info = SVGLayoutInfo {
            viewport_changed: self.SelfNeedsFullLayout(),
            scale_factor_changed: info.scale_factor_changed
                || crate::svg_container_layout::ScaleFactorChanged(
                    old_local_to_parent_transform,
                    self.local_to_parent_transform,
                ),
            ..*info
        };
        let width = self.viewport.width();
        let height = self.viewport.height();
        LayoutContainer(self, &child_info, width, height);
        SVGLayoutResult::new(true, true)
    }
}
impl Deref for LayoutSVGViewportContainer {
    type Target = LayoutSVGGroup;
    fn deref(&self) -> &Self::Target {
        &self.container
    }
}
impl DerefMut for LayoutSVGViewportContainer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.container
    }
}
impl Traceable for LayoutSVGViewportContainer {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.container.Trace(visitor);
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGViewportContainer {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGViewportContainer()
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGViewportContainer, container) == 0);
