//! LayoutReplaced and LayoutImage member bodies (Chromium 6c1d401fcca5,
//! core/layout/layout_replaced.cc, core/layout/layout_image.cc). These are
//! object-model classes: base since R7a. The replaced layout algorithm
//! (core/layout/replaced_layout_algorithm.cc) stays in `replaced_layout`.
#![allow(non_snake_case)]

use foundation::{AspectRatioFit, DynamicTo, IsLtr, LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize};
use style_values::{EObjectFit};
use foundation::{FloatValueForLength, MinimumValueForLength};
use crate::inline_cursor::InlineCursor;
use crate::internal::editing::forward::PositionWithAffinity;
use crate::internal::hit_test_phase::HitTestPhase;
use crate::internal::layout_box::LayoutBox;
use crate::internal::layout_box_model_object::LayoutBoxModelObject;
use crate::internal::layout_invalidation_reason;
use crate::internal::layout_object::{
    HitTestLocation, HitTestResult, LayoutObject, LayoutObjectClass, StyleChangeContext,
};
use crate::internal::layout_replaced::{
    LayoutInputReplaced, LayoutReplaced, LayoutVideo, VideoDisplayMode,
};
use crate::internal::outline_geometry::OutlineOutsetExtent;
use crate::internal::outline_info::LayoutOutlineInfo;
use crate::internal::outline_rect_collector::VectorOutlineRectCollector;
use crate::internal::selection_state::SelectionState;
use layout_geometry::geometry::box_strut::PhysicalBoxStrut;
use layout_geometry::geometry::logical_rect::LogicalRect;
use layout_geometry::geometry::physical_rect::PhysicalRectExt;
use layout_geometry::geometry::writing_mode_converter::WritingModeConverter;
use layout_style::style::basic_shapes::{BasicShape, BasicShapeInset, ShapeType};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;
use layout_style::style::natural_sizing_info::{
    ConcreteObjectSizePhysical, PhysicalNaturalSizingInfo,
};
use layout_style::style::style_difference::StyleDifference;
use layout_style::style::style_overflow_clip_margin::ReferenceBox;

// cpp: core/layout/layout_replaced.cc:67-68
pub fn LayoutReplacedDefaultWidth() -> i32 {
    300
}
pub fn LayoutReplacedDefaultHeight() -> i32 {
    150
}

// cpp: core/layout/layout_replaced.cc:70-70
pub fn LayoutReplacedNew(element: Option<dom_node::Node>) -> LayoutReplaced {
    let box_ = LayoutBox::new(element);
    box_.SetRuntimeClass(LayoutObjectClass::Replaced);
    LayoutReplaced::FromLayoutBox(box_)
}

// cpp: core/layout/layout_replaced.cc:243-285
fn LayoutReplacedComputeVisualEffectOverflowOutsets(this: &mut LayoutReplaced) -> PhysicalBoxStrut {
    this.CheckIsNotDestroyed();
    let style = unsafe { &*this.StylePtr() };
    debug_assert!(style.HasVisualOverflowingEffect());
    let mut outsets = style.BoxDecorationOutsets();
    if style.HasBorderShape() {
        // layout_replaced.cc:247-262 uses the stitched border box.
        let border = PhysicalRect::new(PhysicalOffset::default(), this.StitchedSize());
        let (outer, inner) = crate::layout_engine::PaintLayoutObjectIdentity::ForClipPathGeometry(this)
            .BorderShapeReferenceRects(border, style);
        outsets.Unite(&paint_skia::border_shape::VisualOutsets(style, border, outer, inner));
    }
    if style.HasOutline() {
        let mut info = LayoutOutlineInfo::default();
        let box_: &LayoutBox = this;
        let mut collector = VectorOutlineRectCollector::default();
        box_.AddOutlineRects(
            &mut collector,
            &mut info,
            &PhysicalOffset::default(),
            style.OutlineRectsShouldIncludeBlockInkOverflow(),
        );
        let outline_rects = collector.TakeRects();
        let mut rect = PhysicalRect::default();
        for outline_rect in outline_rects.iter() {
            rect.Unite(outline_rect);
        }
        let size = this.StitchedSize();
        this.SetOutlineMayBeAffectedByDescendants(rect.size != size);
        if style.OutlineStyleIsAuto() || !style.HasBorderShape() {
            rect.Inflate(LayoutUnit::from_signed(OutlineOutsetExtent(style, &info)));
            outsets.Unite(&PhysicalBoxStrut::new(
                -rect.Y(),
                rect.Right() - size.width,
                rect.Bottom() - size.height,
                -rect.X(),
            ));
        }
    }
    outsets
}

// cpp: core/layout/layout_replaced.cc:287-299
fn LayoutReplacedAddVisualEffectOverflow(this: &mut LayoutReplaced) {
    this.CheckIsNotDestroyed();
    if !this.StyleRef().HasVisualOverflowingEffect() {
        return;
    }
    let mut visual_effect_overflow = this.PhysicalBorderBoxRect();
    let outsets = LayoutReplacedComputeVisualEffectOverflowOutsets(this);
    visual_effect_overflow.Expand(&outsets);
    this.AddSelfVisualOverflow(&visual_effect_overflow);
    this.UpdateHasSubpixelVisualEffectOutsets(&outsets);
}

// cpp: core/layout/layout_replaced.cc:301-319
pub fn LayoutReplacedRecalcVisualOverflow(this: &mut LayoutReplaced) {
    this.CheckIsNotDestroyed();
    this.ClearVisualOverflow();
    let object: &mut LayoutObject = this;
    object.RecalcVisualOverflowBase();
    LayoutReplacedAddVisualEffectOverflow(this);
    if this.RespectsCSSOverflow() {
        let content_rect = this.ReplacedContentRect();
        this.AddContentsVisualOverflow(&content_rect);
    }
}

// cpp: core/layout/layout_replaced.cc:74-93
pub fn LayoutReplacedStyleDidChange(
    this: &mut LayoutReplaced,
    diff: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    style_change_context: &StyleChangeContext,
) {
    this.CheckIsNotDestroyed();
    let box_: &mut LayoutBox = this;
    box_.StyleDidChange(diff, old_style, new_style, style_change_context);
    if diff.border_radius_changed() {
        this.SetNeedsPaintPropertyUpdate();
    }
    let old_zoom = if old_style.is_null() {
        ComputedStyleInitialValues::InitialZoom()
    } else {
        unsafe { &*old_style }.EffectiveZoom()
    };
    if new_style.EffectiveZoom() != old_zoom {
        LayoutReplacedNaturalSizeChanged(this);
    }
}

// cpp: core/layout/layout_image.cc:102-117
pub fn LayoutInputReplacedStyleDidChange(
    this: &mut LayoutInputReplaced,
    diff: StyleDifference,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
    style_change_context: &StyleChangeContext,
) {
    let old_zoom = if old_style.is_null() {
        ComputedStyleInitialValues::InitialZoom()
    } else {
        unsafe { &*old_style }.EffectiveZoom()
    };
    LayoutReplacedStyleDidChange(this, diff, old_style, new_style, style_change_context);
    if new_style.EffectiveZoom() != old_zoom {
        this.UpdateNaturalDimensionsFromElementInput();
    }
    let old_orientation = if old_style.is_null() {
        ComputedStyleInitialValues::InitialImageOrientation()
    } else {
        unsafe { &*old_style }.ImageOrientation()
    };
    if new_style.ImageOrientation() != old_orientation {
        this.SetNeedsPaintPropertyUpdate();
        LayoutReplacedNaturalSizeChanged(this);
    }
    // cpp: core/layout/layout_image.cc:118-129. The trace context already
    // carries frame identity; retain the source DOM node identity as event
    // data and avoid the unsized test when tracing is inactive.
    if browser_tracing::enabled() && this.IsUnsizedImage() {
        let node_id = this.DOMNodeHandle().map_or(0, |node| node.Id());
        browser_tracing::instant(
            "devtools.timeline",
            "LayoutImageUnsized",
            &[("node_id", node_id as f64)],
        );
    }
}

// cpp: core/layout/layout_replaced.cc:95-99
pub fn LayoutReplacedNaturalSizeChanged(this: &mut LayoutReplaced) {
    this.CheckIsNotDestroyed();
    if this.IsVideo() {
        let video = unsafe { &mut *(this as *mut LayoutReplaced).cast::<LayoutVideo>() };
        if video.ElementState().show_poster {
            video.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                &raw const layout_invalidation_reason::kSizeChanged,
            );
        }
        super::layout_video::UpdateNaturalSize(video);
        return;
    }
    let object: &mut LayoutObject = this;
    object.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
        &raw const layout_invalidation_reason::kSizeChanged,
    );
}

// cpp: core/layout/layout_replaced.cc:594-597
pub fn LayoutReplacedComputeSpeculativeDecodeSize(
    this: &LayoutReplaced,
) -> gfx::Size {
    this.CheckIsNotDestroyed();
    this.ReplacedContentRect().PixelSnappedSize()
}

// cpp: core/layout/layout_replaced.cc:599-617
pub fn LayoutReplacedLocalSelectionVisualRect(this: &LayoutReplaced) -> PhysicalRect {
    this.CheckIsNotDestroyed();
    if matches!(
        this.GetSelectionState(),
        SelectionState::kNone | SelectionState::kContain
    ) {
        return PhysicalRect::default();
    }
    if this.IsInline() && this.IsInLayoutNGInlineFormattingContext() {
        let mut rect = PhysicalRect::default();
        let mut cursor = InlineCursor::default();
        let object: &LayoutObject = this;
        cursor.MoveToLayoutObject(object);
        while cursor.IsNotNull() {
            rect.Unite(&cursor.CurrentLocalSelectionRectForReplaced());
            cursor.MoveToNextForSameLayoutObject();
        }
        return rect;
    }
    PhysicalRect::new(PhysicalOffset::default(), this.StitchedSize())
}

// cpp: core/layout/layout_replaced.cc:524-559
fn SelectionTopAndBottom(
    layout_replaced: &LayoutReplaced,
    rect: &LogicalRect,
) -> (LayoutUnit, LayoutUnit) {
    let fallback = (rect.BlockStartOffset(), rect.BlockEndOffset());
    if layout_replaced.IsInline() && layout_replaced.IsInLayoutNGInlineFormattingContext() {
        let mut line_box = InlineCursor::default();
        let object: &LayoutObject = layout_replaced;
        line_box.MoveToLayoutObject(object);
        if line_box.IsNull() {
            return fallback;
        }
        line_box.MoveToContainingLine();
        if line_box.IsNull() {
            return fallback;
        }
        let line_style = line_box.Current().Style();
        let converter = WritingModeConverter::new(
            line_style.GetWritingDirection(),
            line_box.ContainerFragment().Size(),
        );
        let physical_rect = line_box.CurrentRectInFirstContainerFragment();
        let logical_rect = converter.ToLogicalRect(physical_rect);
        return (
            logical_rect.offset.block_offset,
            logical_rect.BlockEndOffset(),
        );
    }
    fallback
}

// cpp: core/layout/layout_replaced.cc:561-592
pub fn LayoutReplacedPositionForPoint(
    this: &LayoutReplaced,
    point: &PhysicalOffset,
) -> PositionWithAffinity {
    this.CheckIsNotDestroyed();
    let logical_rect = this.LogicalRectInContainer();
    let (top, bottom) = SelectionTopAndBottom(this, &logical_rect);
    let location_container = this.LocationContainer();
    assert!(!location_container.is_null());
    let logical_point = unsafe { &*location_container }
        .CreateWritingModeConverter()
        .ToLogicalOffset(*point + this.PhysicalLocation(), PhysicalSize::default());
    let block_direction_position = logical_point.block_offset;
    let line_direction_position = logical_point.inline_offset;
    if block_direction_position < top {
        return this.PositionBeforeThis();
    }
    if block_direction_position >= bottom {
        return this.PositionAfterThis();
    }
    if this.DOMNodeHandle().is_some() {
        let is_at_left_side = line_direction_position
            <= logical_rect.offset.inline_offset + logical_rect.InlineSize() / 2;
        let is_at_start = is_at_left_side == IsLtr(this.ResolvedDirection());
        if is_at_start {
            return this.PositionBeforeThis();
        }
        return this.PositionAfterThis();
    }
    let object: &LayoutObject = this;
    object.CreatePositionWithAffinityDefault(0)
}

// cpp: core/layout/layout_replaced.cc:211-236
pub fn LayoutReplacedHitTestChildren(
    this: &LayoutReplaced,
    result: &mut HitTestResult,
    location: &HitTestLocation,
    accumulated_offset: &PhysicalOffset,
    phase: HitTestPhase,
) -> bool {
    this.CheckIsNotDestroyed();
    let mut child = this.SlowLastChild();
    while !child.is_null() {
        let child_ref = unsafe { &*child };
        let previous_sibling = child_ref.PreviousSibling();
        if child_ref.HasLayer() {
            let box_model = DynamicTo::<LayoutBoxModelObject>(child);
            debug_assert!(!box_model.is_null());
            if unsafe { &*box_model }.HasSelfPaintingLayer() {
                child = previous_sibling;
                continue;
            }
        }
        let mut child_accumulated_offset = *accumulated_offset;
        let box_ = DynamicTo::<LayoutBox>(child);
        if !box_.is_null() {
            child_accumulated_offset += unsafe { &*box_ }.PhysicalLocation();
        }
        if unsafe { &mut *child }.NodeAtPoint(result, location, &child_accumulated_offset, phase) {
            return true;
        }
        child = previous_sibling;
    }
    false
}

// cpp: core/layout/layout_replaced.cc:72-72
// The C++ destructor is defaulted and owns no additional fields; Rust drops
// the embedded LayoutBox through its ordinary field lifetime.

// cpp: core/layout/layout_replaced.cc:321-358
pub fn LayoutReplacedComputeObjectViewBoxRect(
    this: &LayoutReplaced,
    sizing_info: &PhysicalNaturalSizingInfo,
) -> Option<PhysicalRect> {
    this.CheckIsNotDestroyed();
    let member = this.StyleRef().ObjectViewBox()?;
    let shape = unsafe { member.GetNonNull()?.as_ref() };
    if !sizing_info.has_width
        || !sizing_info.has_height
        || !this.ShouldApplyObjectViewBox()
        || sizing_info.size.IsEmpty()
    {
        return None;
    }
    debug_assert_eq!(shape.GetType(), ShapeType::kBasicShapeInsetType);
    // The source's checked To<BasicShapeInset> follows the validated dynamic
    // shape tag; the trait-object data pointer is the inset object's address.
    let inset = unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeInset) };
    let natural_size = gfx::SizeF::new(
        sizing_info.size.width.ToFloat(),
        sizing_info.size.height.ToFloat(),
    );
    let left = FloatValueForLength(inset.Left(), natural_size.width());
    let top = FloatValueForLength(inset.Top(), natural_size.height());
    let inset_rect = gfx::RectF::new(
        gfx::PointF::new(left, top),
        gfx::SizeF::new(
            (natural_size.width()
                - left
                - FloatValueForLength(inset.Right(), natural_size.width()))
            .max(0.0),
            (natural_size.height()
                - top
                - FloatValueForLength(inset.Bottom(), natural_size.height()))
            .max(0.0),
        ),
    );
    let view_box_rect = PhysicalRect::EnclosingRect(&inset_rect);
    if view_box_rect.IsEmpty() {
        return None;
    }
    let natural_rect = PhysicalRect::new(PhysicalOffset::default(), sizing_info.size);
    if view_box_rect == natural_rect {
        None
    } else {
        Some(view_box_rect)
    }
}

// cpp: core/layout/layout_replaced.cc:360-424
pub fn LayoutReplacedComputeReplacedContentRect(
    this: &LayoutReplaced,
    base_content_rect: &PhysicalRect,
    sizing_info: &PhysicalNaturalSizingInfo,
) -> PhysicalRect {
    this.CheckIsNotDestroyed();
    let Some(view_box) = LayoutReplacedComputeObjectViewBoxRect(this, sizing_info) else {
        return LayoutReplacedComputeObjectFitAndPositionRect(this, base_content_rect, sizing_info);
    };
    debug_assert!(!view_box.IsEmpty());
    let view_box_paint_rect = LayoutReplacedComputeObjectFitAndPositionRect(
        this,
        base_content_rect,
        &PhysicalNaturalSizingInfo::MakeFixed(&view_box.size),
    );
    if view_box_paint_rect.IsEmpty() {
        return view_box_paint_rect;
    }
    let natural_size = sizing_info.size;
    let scaled_image_size = PhysicalSize::new(
        natural_size
            .width
            .MulDiv(view_box_paint_rect.Width(), view_box.Width()),
        natural_size
            .height
            .MulDiv(view_box_paint_rect.Height(), view_box.Height()),
    );
    let scaled_offset = PhysicalOffset::new(
        view_box
            .X()
            .MulDiv(view_box_paint_rect.Width(), view_box.Width()),
        view_box
            .Y()
            .MulDiv(view_box_paint_rect.Height(), view_box.Height()),
    );
    PhysicalRect::new(
        view_box_paint_rect.offset - scaled_offset,
        scaled_image_size,
    )
}

// cpp: core/layout/layout_replaced.cc:426-488
pub fn LayoutReplacedComputeObjectFitAndPositionRect(
    this: &LayoutReplaced,
    base_content_rect: &PhysicalRect,
    sizing_info: &PhysicalNaturalSizingInfo,
) -> PhysicalRect {
    this.CheckIsNotDestroyed();
    let object_fit = this.StyleRef().GetObjectFit();
    if object_fit == EObjectFit::kFill
        && this.StyleRef().ObjectPosition() == &ComputedStyleInitialValues::InitialObjectPosition()
    {
        return *base_content_rect;
    }
    let intrinsic_size = sizing_info.size;
    let aspect_ratio = sizing_info.aspect_ratio;
    if intrinsic_size.IsEmpty() && aspect_ratio.IsEmpty() {
        return *base_content_rect;
    }
    let mut scaled_intrinsic_size = intrinsic_size;
    let mut object_size = base_content_rect.size;
    match object_fit {
        EObjectFit::kScaleDown | EObjectFit::kContain | EObjectFit::kCover => {
            if object_fit == EObjectFit::kScaleDown {
                if this.IsLayoutImage() {
                    let image =
                        unsafe { &*(this as *const LayoutReplaced).cast::<LayoutInputReplaced>() };
                    scaled_intrinsic_size.ScaleFloat(1.0 / image.ImageDevicePixelRatio());
                }
            }
            if !aspect_ratio.IsEmpty() {
                object_size = object_size.FitToAspectRatio(
                    &aspect_ratio,
                    if object_fit == EObjectFit::kCover {
                        AspectRatioFit::kAspectRatioFitGrow
                    } else {
                        AspectRatioFit::kAspectRatioFitShrink
                    },
                );
            }
            if object_fit == EObjectFit::kScaleDown
                && object_size.width > scaled_intrinsic_size.width
            {
                object_size = if intrinsic_size.IsEmpty() {
                    ConcreteObjectSizePhysical(sizing_info, &base_content_rect.size)
                } else {
                    scaled_intrinsic_size
                };
            }
        }
        EObjectFit::kNone => {
            object_size = if intrinsic_size.IsEmpty() {
                ConcreteObjectSizePhysical(sizing_info, &base_content_rect.size)
            } else {
                scaled_intrinsic_size
            };
        }
        EObjectFit::kFill => {}
    }
    let object_position = PhysicalOffset::new(
        MinimumValueForLength(
            this.StyleRef().ObjectPosition().X(),
            base_content_rect.Width() - object_size.width,
        ),
        MinimumValueForLength(
            this.StyleRef().ObjectPosition().Y(),
            base_content_rect.Height() - object_size.height,
        ),
    );
    PhysicalRect::new(base_content_rect.offset + object_position, object_size)
}

// cpp: core/layout/layout_replaced.cc:490-495
pub fn LayoutReplacedContentRect(this: &LayoutReplaced) -> PhysicalRect {
    this.CheckIsNotDestroyed();
    LayoutReplacedContentRectFrom(this, &this.PhysicalContentBoxRect())
}

// cpp: core/layout/layout_replaced.cc:497-502
pub fn LayoutReplacedContentRectFrom(
    this: &LayoutReplaced,
    base_content_rect: &PhysicalRect,
) -> PhysicalRect {
    this.CheckIsNotDestroyed();
    let rect = LayoutReplacedComputeReplacedContentRect(
        this,
        base_content_rect,
        &this.GetNaturalDimensions(),
    );
    // Source: core/layout/layout_video.cc:188-204. Video output sizes are
    // rounded before paint/compositor handoff so a resize cannot oscillate by
    // one device pixel and force the codec to restart from another I-frame.
    if this.IsVideo()
        && unsafe { &*(this as *const LayoutReplaced).cast::<LayoutVideo>() }.GetDisplayMode()
            == VideoDisplayMode::Video
    {
        LayoutReplaced::PreSnappedRectForPersistentSizing(&rect)
    } else {
        rect
    }
}

// cpp: core/layout/layout_replaced.cc:509-522
pub fn LayoutReplacedComputeNaturalSizingInfo(
    this: &LayoutReplaced,
) -> PhysicalNaturalSizingInfo {
    this.CheckIsNotDestroyed();
    debug_assert!(!this.ShouldApplySizeContainment());
    let mut sizing_info = this.GetNaturalDimensions();
    if let Some(view_box) = LayoutReplacedComputeObjectViewBoxRect(this, &sizing_info) {
        sizing_info.size = view_box.size;
        if !sizing_info.aspect_ratio.IsEmpty() {
            sizing_info.aspect_ratio = sizing_info.size;
        }
    }
    sizing_info
}

// cpp: core/layout/layout_replaced.cc:619-623
pub fn LayoutReplacedRespectsCSSOverflow(this: &LayoutReplaced) -> bool {
    this.CheckIsNotDestroyed();
    // `auto* element = DynamicTo<Element>(GetNode());
    // return element && element->IsReplacedElementRespectingCSSOverflow();`
    this.GetNode()
        .is_some_and(|node| node.IsReplacedElementRespectingCSSOverflow())
}

// cpp: core/layout/layout_replaced.cc:625-644
pub fn LayoutReplacedClipsToContentBox(this: &LayoutReplaced) -> bool {
    this.CheckIsNotDestroyed();
    if !LayoutReplacedRespectsCSSOverflow(this) {
        if this.IsSVGRoot() {
            return this.ShouldClipOverflowAlongBothAxis();
        }
        return true;
    }
    let overflow_clip_margin = this.StyleRef().OverflowClipMargin();
    this.ShouldClipOverflowAlongBothAxis()
        && overflow_clip_margin.as_ref().is_some_and(|margin| {
            margin.GetReferenceBox() == ReferenceBox::kContentBox
                && margin.GetMargin() == LayoutUnit::new()
        })
}

// LayoutImage's natural-dimension virtual returns its retained member.
// cpp: core/layout/layout_image.cc:393-396
pub fn LayoutInputReplacedGetNaturalDimensions(
    this: &LayoutInputReplaced,
) -> PhysicalNaturalSizingInfo {
    this.CheckIsNotDestroyed();
    // LayoutHTMLCanvas::CanvasSizeChanged / GetNaturalDimensions
    // (core/layout/layout_html_canvas.cc:40-42,54-76). The leased element
    // owns the bitmap dimensions independently of its CSS box or context.
    if this.IsCanvas() {
        let element = this.GetNode().expect("LayoutHTMLCanvas has its HTMLCanvasElement");
        let (width, height) = element.GetDocument().CanvasDimensions(element.Index());
        let mut size = PhysicalSize::new(
            LayoutUnit::from_unsigned(width),
            LayoutUnit::from_unsigned(height),
        );
        size.ScaleFloat(this.StyleRef().EffectiveZoom());
        return PhysicalNaturalSizingInfo::MakeFixed(&size);
    }
    if this.IsListMarkerImage() {
        return this.ListMarkerImageNaturalDimensions();
    }
    this.NaturalDimensions()
}

// cpp: core/layout/layout_replaced.h:98-103
// cpp: core/layout/layout_image.cc:393-396
pub fn DispatchLayoutReplacedGetNaturalDimensions(
    this: &LayoutReplaced,
) -> PhysicalNaturalSizingInfo {
    if this.RuntimeClass() == LayoutObjectClass::SvgRoot {
        return this.RequireSvgLayout().RootNaturalDimensions(this);
    }
    assert_eq!(this.RuntimeClass(), LayoutObjectClass::Replaced);
    if this.IsVideo() {
        return super::layout_video::NaturalDimensions(unsafe {
            &*(this as *const LayoutReplaced).cast::<LayoutVideo>()
        });
    }
    // core/layout/layout_iframe.cc:71-111, layout_embedded_content.cc:107-110.
    // Without natural dimensions from a responsive child, LayoutIFrame
    // inherits LayoutEmbeddedContent's absent size. The image cache's 0x0
    // would count as two definite dimensions in ComputeNormalizedNaturalSize.
    if this.IsLayoutIFrame() {
        return PhysicalNaturalSizingInfo::None();
    }
    LayoutInputReplacedGetNaturalDimensions(unsafe {
        &*(this as *const LayoutReplaced as *const LayoutInputReplaced)
    })
}
