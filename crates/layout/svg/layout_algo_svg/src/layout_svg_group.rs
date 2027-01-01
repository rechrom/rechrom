#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::{Traceable, Visitor};
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng_svg/layout_svg_group.h:11-28
#[repr(C)]
pub struct LayoutSVGGroup {
    flow: LayoutBlockFlow,
    pub(crate) effect_bounds: crate::svg_effect_bounds::SvgEffectBoundsCache,
    object_bounds: crate::svg_resources::SvgObjectBounds,
    local_transform: foundation::blink_geometry::transforms::affine_transform::AffineTransform,
    additional_translation: gfx::Vector2dF,
}

impl LayoutSVGGroup {
    // cpp: layoutng_svg/layout_svg_group.cc:11-11
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let flow = LayoutBlockFlow::new(element);
        flow.SetRuntimeClass(LayoutObjectClass::SvgGroup);
        Self {
            flow,
            effect_bounds: Default::default(),
            object_bounds: Default::default(),
            local_transform: Default::default(),
            additional_translation: Default::default(),
        }
    }

    pub(crate) fn ObjectBounds(&self) -> crate::svg_resources::SvgObjectBounds {
        self.object_bounds
    }
    pub(crate) fn UpdateObjectBounds(&mut self) -> bool {
        let bounds = crate::svg_resources::CollectObjectBounds(self);
        self.object_bounds.Update(bounds)
    }

    // cpp: layoutng_svg/layout_svg_group.h:15-15
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGGroup"
    }

    // cpp: layoutng_svg/layout_svg_group.h:16-17
    pub fn CreatesNewFormattingContext(&self) -> bool {
        true
    }

    pub fn CanHaveChildren(&self) -> bool {
        true
    }

    // cpp: layoutng_svg/layout_svg_group.h:25-27
    pub fn IsSVG(&self) -> bool {
        true
    }

    pub fn IsSVGContainer(&self) -> bool {
        true
    }

    pub fn IsSVGTransformableContainer(&self) -> bool {
        true
    }

    // cpp: layoutng_svg/layout_svg_group.cc:12-17
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        if child.is_null() {
            return false;
        }
        // Chromium's SVGContentContainer accepts every renderable SVG child
        // except inline descendants and nested SVG roots. Restricting this to
        // the three common concrete classes rejects valid SVG image/resource
        // objects used by ordinary inline icons.
        let child = unsafe { &*child };
        child.IsSVG() && !child.IsSVGInline() && !child.IsSVGInlineText() && !child.IsSVGRoot()
    }

    // cpp: layoutng_svg/layout_svg_group.cc:19-24
    pub fn AddChild(&mut self, child: *mut LayoutObject, before_child: *mut LayoutObject) {
        assert!(!child.is_null());
        let child_ref = unsafe { &*child };
        // Call the translated derived method directly. Calling through the
        // embedded LayoutBlockFlow selects its HTML child policy, unlike the
        // C++ LayoutSVGModelObject virtual dispatch used by Chromium.
        assert!(
            self.IsChildAllowed(child, child_ref.StyleRef()),
            "class={:?} svg={} inline={} inline_text={} root={}",
            child_ref.RuntimeClass(),
            child_ref.IsSVG(),
            child_ref.IsSVGInline(),
            child_ref.IsSVGInlineText(),
            child_ref.IsSVGRoot()
        );
        unsafe { &mut *(self as *mut Self).cast::<LayoutObject>() }
            .AddChildBase(child, before_child);
    }

    // cpp: layoutng_svg/layout_svg_group.cc:26-34
    pub fn LocalToSVGParentTransform(
        &self,
    ) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
        self.local_transform
    }
    // layout_svg_transformable_container.h:50-53. A <use> offset lives
    // outside the CSS transform replaced by a compositor sample.
    pub(crate) fn HasAdditionalTransform(&self) -> bool {
        !self.additional_translation.IsZero()
    }
    fn UpdateLocalTransform(&mut self) -> bool {
        self.local_transform = crate::svg_viewport::LocalTransform(self);
        // IsA<SVGUseElement>(GetNode()) and its live instance status.
        let use_status = self
            .GetNode()
            .filter(|node| node.IsSVGElement() && node.LocalName() == "use")
            .map(|node| node.SVGUseInstanceStatus());
        let mut relative = false;
        self.additional_translation = gfx::Vector2dF::default();
        if let Some(use_status) = use_status {
            use layout_base::internal::layout_input::SVGUseInstanceStatus;
            match use_status {
                Some(SVGUseInstanceStatus::UnsupportedReference) => {
                    crate::svg_viewport::Unsupported(
                        "SVG use external/normalized/encoded IRI is not translated",
                    )
                }
                Some(SVGUseInstanceStatus::UnsupportedViewport) => {
                    crate::svg_viewport::Unsupported(
                        "SVG use svg/symbol viewport instances are not translated",
                    )
                }
                Some(SVGUseInstanceStatus::UnsupportedSwitch) => {
                    crate::svg_viewport::Unsupported("SVG use switch instances are not translated")
                }
                Some(_) => {}
                None => crate::svg_viewport::Unsupported(
                    "SVG use instance lifecycle was not updated before layout",
                ),
            }
            // LayoutSVGTransformableContainer::UpdateLocalTransform: canonical
            // transform followed by use X/Y, resolved in the parent viewport.
            let style = self.StyleRef();
            if !style.X().HasOnlyFixedAndPercent() || !style.Y().HasOnlyFixedAndPercent() {
                crate::svg_viewport::Unsupported("nonlinear SVG use X/Y is not translated");
            }
            let viewport = crate::svg_viewport::ResolveViewport(self);
            let offset = crate::svg_length_functions::VectorForLengthPair(
                style.X(),
                style.Y(),
                style.EffectiveZoom(),
                &viewport,
            );
            relative = style.X().HasPercent() || style.Y().HasPercent();
            self.additional_translation = offset;
            self.local_transform
                .Translate(f64::from(offset.x()), f64::from(offset.y()));
        }
        relative
    }
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        let old_local_transform = self.local_transform;
        let relative = self.UpdateLocalTransform();
        // LayoutSVGContainer::UpdateSVGLayout (layout_svg_container.cc:59-74).
        let child_info = SVGLayoutInfo {
            scale_factor_changed: info.scale_factor_changed
                || crate::svg_container_layout::ScaleFactorChanged(
                    old_local_transform,
                    self.local_transform,
                ),
            ..*info
        };
        let mut result = crate::svg_container_layout::LayoutContainer(self, &child_info, 0.0, 0.0);
        // TransformHelper reference-box dependent transforms commit after the
        // native SVGContentContainer has updated its child object bounds.
        if self.StyleRef().HasTransform()
            && self
                .StyleRef()
                .UsedTransformBox(layout_style::style::style_transform::TransformBoxContext::kSvg)
                != style_values::ETransformBox::kViewBox
        {
            self.UpdateLocalTransform();
        }
        // A changed local transform (a <use> x/y resolved against a resized
        // viewport, a reference-box dependent transform) is
        // SetNeedsTransformUpdate, which LayoutSVGContainer implements as
        // SetNeedsPaintPropertyUpdate (layout_svg_container.h; svg_element.cc
        // InvalidateRelativeLengthClients marks it for relative lengths): the
        // SVG child Transform node reads LocalToSVGParentTransform
        // (PaintPropertyTreeBuilder::UpdateTransformForSVGChild). As in
        // LayoutSVGViewportContainer::UpdateSVGLayout.
        if self.local_transform != old_local_transform {
            self.SetNeedsPaintPropertyUpdate();
        }
        result.has_viewport_dependence |= relative;
        result
    }
}

// C++ virtual dispatch is registered by the SVG assembly once installed.
pub fn SvgGroupAddChild(
    flow: &mut LayoutBlockFlow,
    child: *mut LayoutObject,
    before_child: *mut LayoutObject,
) {
    let group = unsafe { &mut *(flow as *mut LayoutBlockFlow).cast::<LayoutSVGGroup>() };
    if group.RuntimeClass() == LayoutObjectClass::SvgForeignObject {
        let foreign = unsafe {
            &*(flow as *const LayoutBlockFlow)
                .cast::<crate::layout_svg_foreign_object::LayoutSVGForeignObject>()
        };
        assert!(foreign.IsChildAllowed(child, unsafe { &*child }.StyleRef()));
        flow.AddChild(child, before_child);
    } else {
        group.AddChild(child, before_child);
    }
}

impl Deref for LayoutSVGGroup {
    type Target = LayoutBlockFlow;
    fn deref(&self) -> &Self::Target {
        &self.flow
    }
}

impl DerefMut for LayoutSVGGroup {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.flow
    }
}

const _: () = assert!(std::mem::offset_of!(LayoutSVGGroup, flow) == 0);

impl Traceable for LayoutSVGGroup {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.flow.Trace(visitor);
    }
}

// core/layout/svg/layout_svg_model_object.cc::StyleDidChange and
// layout_svg_viewport_container.cc:133-146. Chromium SVG transforms participate
// in SVG layout (including descendant text scaling), even when ordinary CSS
// boxes can commit the same style change as paint-only.
pub fn SvgContainerStyleDidChange(
    flow: &mut LayoutBlockFlow,
    difference: layout_style::style::style_difference::StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    context: &layout_base::internal::layout_object::StyleChangeContext,
) {
    flow.StyleDidChange(difference, old_style, new_style, context);
    if !old_style.is_null() && difference.transform_changed() {
        flow.SetNeedsLayout(
            &raw const layout_base::internal::layout_invalidation_reason::kStyleChange,
        );
    }
    if let Some(old) = unsafe { old_style.as_ref() } {
        if old.X() != new_style.X() || old.Y() != new_style.Y() {
            flow.SetNeedsLayout(
                &raw const layout_base::internal::layout_invalidation_reason::kStyleChange,
            );
        }
        if old.OverflowX() != new_style.OverflowX() {
            flow.SetNeedsPaintPropertyUpdate();
        }
    }
    // The resource classes' StyleDidChange overrides
    // (layout_svg_resource_container.cc:196-208,
    // layout_svg_resource_clipper.cc:311-320).
    {
        let object: &LayoutObject = flow;
        match object.RuntimeClass() {
            LayoutObjectClass::SvgResourceClipper => crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_clipper::LayoutSVGResourceClipper,
            >(object)
            .StyleDidChange(difference, old_style.is_null()),
            LayoutObjectClass::SvgResourceMasker => crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_masker::LayoutSVGResourceMasker,
            >(object)
            .StyleDidChange(old_style, new_style),
            _ if object.IsSVGResourceContainer() => crate::layout_svg_resource_container::Downcast::<
                crate::layout_svg_resource_container::LayoutSVGResourceContainer,
            >(object)
            .ResourceStyleDidChange(old_style.is_null()),
            _ => {}
        }
    }
    // LayoutSVGModelObject::StyleDidChange (layout_svg_model_object.cc:
    // 198-199): `if (diff.HasDifference())
    // LayoutSVGResourceContainer::StyleChanged(*this, diff)`.
    crate::layout_svg_resource_container::StyleChanged(flow, difference);
}
