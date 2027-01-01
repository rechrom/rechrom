#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::{DynamicTo, LayoutUnit, PhysicalRect, PhysicalSize, Traceable, Visitor};
use layout_base::internal::svg_layout_engine::SvgRootSizingInfo;
use layout_base::internal::layout_box_model_object::LayoutBoxModelObject;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::layout_object_child_list::LayoutObjectChildList;
use layout_base::internal::layout_replaced::LayoutReplaced;
use layout_base::internal::svg_layout_info::SVGLayoutInfo;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::natural_sizing_info::PhysicalNaturalSizingInfo;

// cpp: layoutng_svg/layout_svg_root.h:10-50
#[repr(C)]
pub struct LayoutSVGRoot {
    replaced: LayoutReplaced,
    pub(crate) effect_bounds: crate::svg_effect_bounds::SvgEffectBoundsCache,
    children: LayoutObjectChildList,
    object_bounds: crate::svg_resources::SvgObjectBounds,
    container_scale: gfx::Vector2dF,
    container_scale_changed: bool,
    container_size: PhysicalSize,
    viewport: gfx::RectF,
    content_transform: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
}

impl LayoutSVGRoot {
    // cpp: layoutng_svg/svg_layout_objects.cc:55-56
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let replaced = LayoutReplaced::new(element);
        replaced.SetRuntimeClass(LayoutObjectClass::SvgRoot);
        Self {
            replaced,
            effect_bounds: Default::default(),
            children: LayoutObjectChildList::default(),
            object_bounds: Default::default(),
            container_scale: gfx::Vector2dF::new(1., 1.),
            container_scale_changed: false,
            container_size: PhysicalSize::default(),
            viewport: Default::default(),
            content_transform: Default::default(),
        }
    }

    pub fn ContainerScale(&self) -> gfx::Vector2dF {
        self.container_scale
    }
    pub fn SetContainerScale(&mut self, scale: gfx::Vector2dF) {
        if self.container_scale != scale {
            // LayoutSVGRoot::SetContainerScale (layout_svg_root.cc:471-480).
            self.container_scale = scale;
            self.container_scale_changed = true;
            self.SetNeedsLayoutAndFullPaintInvalidation(
                &raw const layout_base::internal::layout_invalidation_reason::kSvgChanged,
            );
        }
    }
    pub(crate) fn ObjectBounds(&self) -> crate::svg_resources::SvgObjectBounds {
        self.object_bounds
    }

    // cpp: layoutng_svg/layout_svg_root.h:19-27
    pub fn IsEmbeddedThroughFrameContainingSVGDocument(&self) -> bool {
        false
    }
    pub fn LogicalSizeScaleFactorForPercentageLengths(&self) -> f64 {
        1.0
    }
    pub fn FirstChild(&self) -> *mut LayoutObject {
        self.children.FirstChild()
    }
    pub fn LastChild(&self) -> *mut LayoutObject {
        self.children.LastChild()
    }
    pub fn GetContainerSize(&self) -> PhysicalSize {
        self.container_size
    }
    // core/layout/svg/layout_svg_root.h: SVGImage supplies this before layout.
    pub fn SetContainerSize(&mut self, size: PhysicalSize) {
        if self.container_size == size {
            return;
        }
        self.container_size = size;
        self.SetNeedsLayoutAndFullPaintInvalidation(
            &raw const layout_base::internal::layout_invalidation_reason::kSizeChanged,
        );
    }
    pub fn ViewportSize(&self) -> gfx::SizeF {
        self.viewport.size()
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGRoot"
    }
    pub fn CanHaveChildren(&self) -> bool {
        true
    }
    pub fn IsSVG(&self) -> bool {
        true
    }
    pub fn IsSVGRoot(&self) -> bool {
        true
    }
    pub fn ShouldApplyObjectViewBox(&self) -> bool {
        false
    }
    pub fn VirtualChildren(&self) -> &LayoutObjectChildList {
        &self.children
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:63-68
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        !child.is_null() && {
            let child = unsafe { &*child };
            child.IsSVGText()
                || child.IsSVGShape()
                || child.IsSVGImage()
                || child.IsSVGContainer()
                || child.IsSVGForeignObject()
        }
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:70-76
    pub fn AddChild(&mut self, child: *mut LayoutObject, before_child: *mut LayoutObject) {
        assert!(!child.is_null());
        assert!(self.IsChildAllowed(child, unsafe { &*child }.StyleRef()));
        self.AddChildBase(child, before_child);
    }
    pub fn RemoveChild(&mut self, child: *mut LayoutObject) {
        self.RemoveChildBase(child);
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:79-103
    pub fn GetNaturalDimensions(&self) -> PhysicalNaturalSizingInfo {
        // To<SVGSVGElement>(GetNode()) intrinsic width/height and viewBox.
        let node = self.GetNode();
        debug_assert!(node.is_some_and(|node| node.IsElementNode()));
        let mut result = PhysicalNaturalSizingInfo::None();
        let Some(data) = node.and_then(|node| node.SVGNaturalSizing()) else {
            return result;
        };
        let zoom = self.StyleRef().EffectiveZoom() as f64;
        if let Some(width) = data.width {
            result.size.width = LayoutUnit::from_f64(width * zoom);
            result.has_width = true;
        }
        if let Some(height) = data.height {
            result.size.height = LayoutUnit::from_f64(height * zoom);
            result.has_height = true;
        }
        if let Some(ratio) = data.aspect_ratio.filter(|ratio| *ratio > 0.0) {
            result.aspect_ratio = PhysicalSize::new(
                LayoutUnit::from_f64(ratio * 1000.0),
                LayoutUnit::from_signed(1000),
            );
        } else if result.has_width && result.has_height && !result.size.IsEmpty() {
            result.aspect_ratio = result.size;
        }
        result
    }

    // cpp: layoutng_svg/svg_layout_objects_layout.cc:15-34
    pub fn ContentTransform(
        &self,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        self.content_transform
    }
    pub fn PaintGeometry(&self) -> layout_base::fragment_tree::SvgViewportGeometry {
        crate::svg_viewport::Geometry(self, self.viewport, self.content_transform, false)
    }

    // layout_svg_root.cc:215-244. Keep SVG overflow in the original LayoutBox
    // sidecar so generic hit-test rejection consumes the native source result.
    pub fn AddSVGContentsVisualOverflow(&mut self) {
        if self.ClipsToContentBox() {
            return;
        }
        use layout_geometry::geometry::physical_rect::PhysicalRectExt;
        let bounds = self
            .ContentTransform()
            .MapRect(self.object_bounds.decorated);
        let mut rect = PhysicalRect::EnclosingRect(&bounds);
        rect.Intersect(&PhysicalRect::from(foundation::InfiniteIntRect()));
        self.AddContentsVisualOverflow(&rect);
    }
    pub fn VisualOverflowRectIncludingFilters(&self) -> PhysicalRect {
        use layout_geometry::geometry::physical_rect::PhysicalRectExt;
        let bounds = crate::svg_container_layout::ContentVisualOverflowIncludingFilters(self);
        let bounds = self.ContentTransform().MapRect(bounds);
        let mut rect = self.ApplyFiltersToRect(&PhysicalRect::EnclosingRect(&bounds));
        rect.Intersect(&PhysicalRect::from(foundation::InfiniteIntRect()));
        rect
    }
    pub fn LayoutRoot(&mut self, content_rect: &PhysicalRect) {
        let old_size = self.viewport.size();
        let old_transform = self.content_transform;
        self.viewport = gfx::RectF::new(
            gfx::PointF::new(
                content_rect.offset.left.ToFloat(),
                content_rect.offset.top.ToFloat(),
            ),
            gfx::SizeF::new(
                content_rect.size.width.ToFloat(),
                content_rect.size.height.ToFloat(),
            ),
        );
        // To<SVGSVGElement>(GetNode())->CurrentTranslate().
        let translate = self
            .GetNode()
            .filter(|node| node.IsSVGElement() && node.LocalName() == "svg")
            .map_or([0.; 2], |node| node.SVGCurrentTranslate());
        // LayoutSVGRoot::BuildLocalToBorderBoxTransform, cc:434-454.
        self.content_transform =
            foundation::blink_geometry::transforms::affine_transform::AffineTransform::new(
                1.0,
                0.0,
                0.0,
                1.0,
                self.viewport.x() as f64 + translate[0] as f64,
                self.viewport.y() as f64 + translate[1] as f64,
            );
        if crate::svg_viewport::ViewBox(self).is_some() {
            self.content_transform
                .PreConcat(crate::svg_viewport::ViewBoxTransform(
                    crate::svg_viewport::ViewBox(self),
                    self.viewport.size(),
                ));
        } else {
            let zoom = self.StyleRef().EffectiveZoom() as f64;
            self.content_transform.Scale(zoom, zoom);
        }
        let mut object = (self as *mut Self).cast::<LayoutObject>();
        while !object.is_null() {
            let box_model = DynamicTo::<LayoutBoxModelObject>(object);
            if !box_model.is_null() {
                unsafe { &mut *box_model }.UpdateTransform();
            }
            object = unsafe { &*object }.Parent();
        }
        // LayoutSVGRoot::LayoutRoot (core/layout/svg/layout_svg_root.cc:
        // 165-195). A dirty descendant does not imply a new SVG viewport.
        let info = SVGLayoutInfo {
            scale_factor_changed: crate::svg_container_layout::ScaleFactorChanged(
                old_transform, self.content_transform,
            ) || self.container_scale_changed,
            viewport_changed: self.SelfNeedsFullLayout() || old_size != self.viewport.size(),
            ..SVGLayoutInfo::default()
        };
        self.container_scale_changed = false;
        let mut child = self.FirstChild();
        while let Some(current) = unsafe { child.as_mut() } {
            crate::svg_container_layout::LayoutChild(current, &info);
            child = current.NextSibling();
        }
        // LayoutSVGRoot::LayoutRoot (layout_svg_root.cc:195-212).
        let bounds = crate::svg_resources::CollectObjectBounds(self);
        if self.object_bounds.Update(bounds) {
            self.SetNeedsPaintPropertyUpdate();
        }
        if old_transform != self.content_transform || info.viewport_changed {
            self.SetSubtreeShouldCheckForPaintInvalidation();
            self.SetNeedsPaintPropertyUpdate();
            if let Some(layer) = unsafe { self.Layer().as_mut() } {
                layer.SetNeedsCompositingInputsUpdate();
            }
        }
        self.AddSVGContentsVisualOverflow();
    }
}

impl Deref for LayoutSVGRoot {
    type Target = LayoutReplaced;
    fn deref(&self) -> &Self::Target {
        &self.replaced
    }
}
impl DerefMut for LayoutSVGRoot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.replaced
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGRoot, replaced) == 0);
impl Traceable for LayoutSVGRoot {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.children.Trace(visitor);
        self.replaced.Trace(visitor);
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGRoot {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGRoot()
    }
}

pub fn SvgRootAddChild(
    object: &mut LayoutObject,
    child: *mut LayoutObject,
    before: *mut LayoutObject,
) {
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }.AddChild(child, before);
}
pub fn SvgRootRemoveChild(object: &mut LayoutObject, child: *mut LayoutObject) {
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }.RemoveChild(child);
}
pub fn SvgRootChildren(object: &LayoutObject) -> *mut LayoutObjectChildList {
    unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }.VirtualChildren()
        as *const LayoutObjectChildList as *mut LayoutObjectChildList
}
pub fn SvgRootNaturalDimensions(object: &LayoutObject) -> PhysicalNaturalSizingInfo {
    unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }.GetNaturalDimensions()
}
pub fn SvgRootLayout(object: &mut LayoutObject, rect: &PhysicalRect) {
    let _trace = browser_tracing::span("layout", "layout_algo_svg.RootLayout");
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }.LayoutRoot(rect);
}
pub fn SvgRootSetContainerScale(object: &mut LayoutObject, scale: gfx::Vector2dF) {
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }.SetContainerScale(scale);
}
pub fn SvgRootSetContainerSize(object: &mut LayoutObject, size: PhysicalSize) {
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }.SetContainerSize(size);
}
pub fn QuerySvgRootSizing(object: &LayoutObject) -> SvgRootSizingInfo {
    let root = unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() };
    let size = root.GetContainerSize();
    SvgRootSizingInfo {
        container_width: size.width,
        container_height: size.height,
        embedded_through_frame: root.IsEmbeddedThroughFrameContainingSVGDocument(),
        logical_size_scale_factor: root.LogicalSizeScaleFactorForPercentageLengths(),
    }
}
