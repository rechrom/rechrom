#![allow(non_snake_case)]

use std::ops::{Deref, DerefMut};

use foundation::{ DowncastFrom, DynamicTo, Traceable, Visitor};
use layout_base::internal::block_node::BlockNode;
use layout_base::internal::constraint_space_builder::ConstraintSpaceBuilder;
use layout_base::internal::layout_block::LayoutBlock;
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::layout_text::LayoutText;
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_geometry::geometry::logical_size::LogicalSize;
use layout_style::style::computed_style::ComputedStyle;

// cpp: layoutng_svg/layout_svg_text.h:10-33
#[repr(C)]
pub struct LayoutSVGText {
    flow: LayoutBlockFlow,
    pub(crate) effect_bounds: crate::svg_effect_bounds::SvgEffectBoundsCache,
    needs_text_metrics_update: bool,
}

impl LayoutSVGText {
    // cpp: layoutng_svg/svg_layout_objects.cc:105-105
    pub fn new(element: Option<layout_base::internal::layout_object_factory_set::DOMNode>) -> Self {
        let flow = LayoutBlockFlow::new(element);
        flow.SetRuntimeClass(LayoutObjectClass::SvgText);
        Self {
            flow,
            effect_bounds: Default::default(),
            needs_text_metrics_update: true,
        }
    }

    // Chromium layout_svg_text.cc:283-286.
    pub fn IsObjectBoundingBoxValid(&self) -> bool {
        self.PhysicalFragments().HasFragmentItems()
    }

    // Chromium layout_svg_text.cc:288-312. Read the completed source fragment
    // positions without the integer rounding in RectInContainerFragment.
    pub fn ObjectBoundingBox(&self) -> gfx::RectF {
        let mut bounds = gfx::RectF::default();
        for fragment in self.PhysicalFragments() {
            let Some(items) = (unsafe { fragment.Items().as_ref() }) else {
                continue;
            };
            for item in items.Items() {
                if item.IsSvgText() {
                    bounds.Union(item.ObjectBoundingBox(items));
                }
            }
        }
        bounds
    }

    // cpp: layoutng_svg/layout_svg_text.h:14-25
    pub fn SetNeedsTextMetricsUpdate(&mut self) {
        self.needs_text_metrics_update = true;
        self.SetNeedsCollectInlines();
    }
    // cpp: layoutng_svg/svg_layout_objects.cc:107-109
    pub fn NeedsTextMetricsUpdate(&self) -> bool {
        self.needs_text_metrics_update
    }
    pub fn GetName(&self) -> &'static str {
        "LayoutSVGText"
    }
    pub fn CreatesNewFormattingContext(&self) -> bool {
        true
    }
    pub fn IsSVG(&self) -> bool {
        true
    }
    pub fn IsSVGText(&self) -> bool {
        true
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:111-114
    pub fn IsChildAllowed(&self, child: *mut LayoutObject, _style: &ComputedStyle) -> bool {
        // core/layout/svg/layout_svg_text.cc:96-101 and
        // svg_layout_support.cc:323-328. Admission precedes SetStyle, so
        // use the SVG class, not CSS inline display.
        unsafe { child.as_ref() }.is_some_and(|object| {
            object.IsSVGInline()
                || (object.IsSVGInlineText()
                    && !unsafe { &*child.cast::<LayoutText>() }.HasEmptyText())
        })
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:116-125
    pub fn AddChild(&mut self, child: *mut LayoutObject, before: *mut LayoutObject) {
        assert!(!child.is_null());
        assert!(self.IsChildAllowed(child, unsafe { &*child }.StyleRef()));
        self.flow.AddChild(child, before);
        self.SetNeedsCollectInlines();
    }
    pub fn RemoveChild(&mut self, child: *mut LayoutObject) {
        self.flow.RemoveChild(child);
        self.SetNeedsCollectInlines();
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:127-134
    pub fn InsertedIntoTree(&mut self) {
        let box_ = unsafe { &mut *(self as *mut Self).cast::<LayoutBox>() };
        box_.InsertedIntoTree();
        let mut ancestor = self.Parent();
        while !ancestor.is_null() {
            let block = DynamicTo::<LayoutBlock>(ancestor);
            if !block.is_null() {
                unsafe { &mut *block }.AddSvgTextDescendant(box_);
            }
            ancestor = unsafe { &*ancestor }.Parent();
        }
    }

    // cpp: layoutng_svg/svg_layout_objects.cc:136-143
    pub fn WillBeRemovedFromTree(&mut self) {
        let box_ = unsafe { &mut *(self as *mut Self).cast::<LayoutBox>() };
        let mut ancestor = self.Parent();
        while !ancestor.is_null() {
            let block = DynamicTo::<LayoutBlock>(ancestor);
            if !block.is_null() {
                unsafe { &mut *block }.RemoveSvgTextDescendant(box_);
            }
            ancestor = unsafe { &*ancestor }.Parent();
        }
        box_.WillBeRemovedFromTree();
    }

    // cpp: layoutng_svg/svg_layout_objects_layout.cc:31-48
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        if self.needs_text_metrics_update || info.scale_factor_changed || info.viewport_changed {
            let mut child = self.FirstChild();
            let this = (self as *mut Self).cast::<LayoutObject>();
            while !child.is_null() {
                if unsafe { &*child }.IsSVGInlineText() {
                    self.RequireSvgLayout()
                        .SvgInlineTextUpdateScaledFont(unsafe { &mut *child });
                }
                child = unsafe { &*child }.NextInPreOrder(this);
            }
            self.SetNeedsCollectInlines();
            self.needs_text_metrics_update = false;
        }
        let style = self.StyleRef();
        let mut builder = ConstraintSpaceBuilder::new_without_parent_space(
            style.GetWritingMode(),
            style.GetWritingDirection(),
            true,
            true,
            false,
        );
        builder.SetAvailableSize(LogicalSize::default());
        let space = builder.ToConstraintSpace();
        BlockNode::new((self as *mut Self).cast()).Layout(
            &space,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
        );
        // layout_svg_text.cc:165-180,276. SVG text shares a single
        // transform even when the non-scaling stroke belongs to a tspan.
        let this = (self as *const Self).cast::<LayoutObject>();
        let non_scaling = style_values::EVectorEffect::kNonScalingStroke;
        let mut affects = self.StyleRef().VectorEffect() == non_scaling;
        let mut child = self.FirstChild();
        while !affects && !child.is_null() {
            let descendant = unsafe { &*child };
            affects = descendant.IsSVGInline() && descendant.StyleRef().VectorEffect() == non_scaling;
            child = descendant.NextInPreOrder(this);
        }
        self.SetTransformAffectsVectorEffect(affects);
        SVGLayoutResult::new(true, true)
    }
}

impl Deref for LayoutSVGText {
    type Target = LayoutBlockFlow;
    fn deref(&self) -> &Self::Target {
        &self.flow
    }
}
impl DerefMut for LayoutSVGText {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.flow
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGText, flow) == 0);
impl Traceable for LayoutSVGText {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.flow.Trace(visitor);
    }
}
impl DowncastFrom<LayoutObject> for LayoutSVGText {
    // cpp: layoutng_svg/layout_svg_text.h:35-38
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGText()
    }
}

pub fn SvgTextAddChild(
    flow: &mut LayoutBlockFlow,
    child: *mut LayoutObject,
    before: *mut LayoutObject,
) {
    unsafe { &mut *(flow as *mut LayoutBlockFlow).cast::<LayoutSVGText>() }.AddChild(child, before)
}
pub fn SvgTextRemoveChild(flow: &mut LayoutBlockFlow, child: *mut LayoutObject) {
    unsafe { &mut *(flow as *mut LayoutBlockFlow).cast::<LayoutSVGText>() }.RemoveChild(child)
}
pub fn SvgTextInsertedIntoTree(flow: &mut LayoutBlockFlow) {
    unsafe { &mut *(flow as *mut LayoutBlockFlow).cast::<LayoutSVGText>() }.InsertedIntoTree()
}
pub fn SvgTextWillBeRemovedFromTree(flow: &mut LayoutBlockFlow) {
    unsafe { &mut *(flow as *mut LayoutBlockFlow).cast::<LayoutSVGText>() }.WillBeRemovedFromTree()
}
// Chromium layout_svg_text.cc:34-42,400-405,429-431. Positioning
// attributes on a tspan are resolved by the enclosing text's CollectInlines.
// Set the flag on that formatting context without dirtying its ancestors
// or asking for new scaled fonts.
pub(crate) fn SvgTextPositioningValuesChanged(object: &mut LayoutObject) {
    let mut ancestor = std::ptr::from_mut(object);
    while let Some(current) = unsafe { ancestor.as_mut() } {
        if current.IsSVGText() {
            current.SetNeedsCollectInlinesFlag(true);
            return;
        }
        ancestor = current.Parent();
    }
}
pub fn SvgTextSetNeedsMetricsUpdate(object: &mut LayoutObject) {
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGText>() }
        .SetNeedsTextMetricsUpdate()
}
