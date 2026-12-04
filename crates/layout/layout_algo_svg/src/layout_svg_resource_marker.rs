//! LayoutSVGResourceMarker. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/svg/layout_svg_resource_marker.{h,cc}:46-191. Marker geometry
//! borrows its native descendants; this resource never consumes flattened
//! paint data.
#![allow(non_snake_case)]
use crate::layout_svg_resource_container::{
    kBoundariesInvalidation, kLayoutInvalidation, LayoutSVGResourceContainer,
};
use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_style::style::computed_style::ComputedStyle;
use std::ops::{Deref, DerefMut};
#[repr(C)]
pub struct LayoutSVGResourceMarker {
    resource: LayoutSVGResourceContainer,
    viewport: foundation::gfx::SizeF,
    local_transform: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
    is_in_layout: std::cell::Cell<bool>,
}
impl LayoutSVGResourceMarker {
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let resource = LayoutSVGResourceContainer::new(element);
        resource.SetRuntimeClass(LayoutObjectClass::SvgResourceMarker);
        Self {
            resource,
            viewport: Default::default(),
            local_transform: Default::default(),
            is_in_layout: Default::default(),
        }
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGResourceMarker"
    }

    /// layout_svg_resource_marker.cc:63-66.
    pub fn RemoveAllClientsFromCache(&self) {
        self.MarkAllClientsForInvalidation(kLayoutInvalidation | kBoundariesInvalidation);
    }

    fn MarkerData(&self) -> layout_base::internal::layout_input::SvgMarkerData {
        // SVGMarkerElement's animated refX/refY/markerWidth/markerHeight,
        // markerUnits and orient, read from GetNode().
        use layout_base::internal::layout_input::{
            SVGMarkerOrientValue, SvgMarkerData, SvgMarkerOrient,
        };
        let node = self
            .GetNode()
            .filter(|node| node.IsSVGElement() && node.LocalName() == "marker")
            .expect("native SVGMarkerElement owns its animated marker data");
        SvgMarkerData {
            lengths: node.SVGMarkerLengthValues(),
            container_sizes: node.SVGLengthContainerSizes(),
            stroke_width_units: node.FastGetAttribute("markerUnits") != Some("userSpaceOnUse"),
            orient: match node.SVGMarkerOrient() {
                SVGMarkerOrientValue::Auto => SvgMarkerOrient::Auto,
                SVGMarkerOrientValue::AutoStartReverse => SvgMarkerOrient::AutoStartReverse,
                SVGMarkerOrientValue::Angle(angle) => SvgMarkerOrient::Angle(angle),
            },
        }
    }
    pub fn Viewport(&self) -> foundation::gfx::RectF {
        foundation::gfx::RectF::new(Default::default(), self.viewport)
    }
    pub fn LocalToSVGParentTransform(
        &self,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        self.local_transform
    }
    pub fn ReferencePoint(&self) -> foundation::gfx::PointF {
        let data = self.MarkerData();
        foundation::gfx::PointF::new(
            crate::svg_length_context::Value(self, &data.lengths.ref_x, true, data.container_sizes),
            crate::svg_length_context::Value(
                self,
                &data.lengths.ref_y,
                false,
                data.container_sizes,
            ),
        )
    }
    pub fn ShouldPaint(&self) -> bool {
        crate::svg_viewport::ViewBox(self)
            .is_none_or(|viewbox| viewbox.width > 0. && viewbox.height > 0.)
    }
    pub(crate) fn MarkerTransformation(
        &self,
        position: &crate::svg_marker_data::MarkerPosition,
        stroke_width: f32,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        use layout_base::internal::layout_input::SvgMarkerOrient as Orient;
        let data = self.MarkerData();
        let scale = if data.stroke_width_units {
            stroke_width
        } else {
            1.
        };
        let angle = match data.orient {
            Orient::Angle(angle) => angle as f64,
            Orient::Auto => position.angle as f64,
            Orient::AutoStartReverse => {
                position.angle as f64
                    + if position.kind == crate::svg_marker_data::MarkerType::Start {
                        180.
                    } else {
                        0.
                    }
            }
        };
        let mut transform =
            foundation::blink_geometry::transforms::affine_transform::AffineTransform::default();
        transform
            .Translate(position.origin.x() as f64, position.origin.y() as f64)
            .Rotate(angle)
            .Scale(scale as f64, scale as f64);
        let reference = self.local_transform.MapPoint(&self.ReferencePoint());
        transform.Translate(-reference.x() as f64, -reference.y() as f64);
        transform
    }
    pub(crate) fn MarkerBoundaries(
        &self,
        marker_transform:&foundation::blink_geometry::transforms::affine_transform::AffineTransform,
    ) -> foundation::gfx::RectF {
        // marker.cc:89-101. LayoutSVGContainer::VisualRectInLocalSVGCoordinates
        // is its resident decorated bounds, before this marker's viewBox map.
        marker_transform.MapRect(self.local_transform.MapRect(self.ObjectBounds().decorated))
    }
    pub fn UpdateSVGLayout(
        &mut self,
        info: &layout_base::internal::svg_layout_info::SVGLayoutInfo,
    ) -> layout_base::internal::svg_layout_info::SVGLayoutResult {
        if self.is_in_layout.replace(true) {
            return layout_base::internal::svg_layout_info::SVGLayoutResult::new(
                false, false,
            );
        }
        struct Reset(*const std::cell::Cell<bool>);
        impl Drop for Reset {
            fn drop(&mut self) {
                unsafe { &*self.0 }.set(false);
            }
        }
        let _reset = Reset(&self.is_in_layout);
        let data = self.MarkerData();
        self.viewport = foundation::gfx::SizeF::new(
            crate::svg_length_context::Value(self, &data.lengths.width, true, data.container_sizes),
            crate::svg_length_context::Value(
                self,
                &data.lengths.height,
                false,
                data.container_sizes,
            ),
        );
        self.local_transform = crate::svg_viewport::ViewBoxTransform(
            crate::svg_viewport::ViewBox(self),
            self.viewport,
        );
        // The marker follows LayoutSVGContainer, bypassing the hidden-layout
        // override, and owns its own reentrant resource-layout guard.
        let mut result = crate::svg_container_layout::LayoutContainer(self, info, 0., 0.);
        result.has_viewport_dependence |= [
            &data.lengths.width,
            &data.lengths.height,
            &data.lengths.ref_x,
            &data.lengths.ref_y,
        ]
        .into_iter()
        .any(|value| crate::svg_length_context::IsRelative(value));
        result
    }
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        unsafe { child.as_ref() }.is_some_and(|child| {
            child.IsSVG() && !child.IsSVGInline() && !child.IsSVGInlineText() && !child.IsSVGRoot()
        })
    }
}
impl Deref for LayoutSVGResourceMarker {
    type Target = LayoutSVGResourceContainer;
    fn deref(&self) -> &Self::Target {
        &self.resource
    }
}
impl DerefMut for LayoutSVGResourceMarker {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.resource
    }
}
impl Traceable for LayoutSVGResourceMarker {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.resource.Trace(visitor)
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceMarker {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.RuntimeClass() == LayoutObjectClass::SvgResourceMarker
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceMarker, resource) == 0);
