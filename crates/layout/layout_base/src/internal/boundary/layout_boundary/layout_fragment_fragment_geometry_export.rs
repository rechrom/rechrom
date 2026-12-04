//! Chromium fragment-local geometry projection.
//!
//! SVG text transforms, stitched decoration geometry and box paint geometry
//! are fragment output concerns and keep package-qualified sampling symbols
//! here.

#![allow(non_snake_case)]

use super::*;
use crate::internal::outline_info::LayoutOutlineInfo;
use crate::internal::outline_rect_collector::VectorOutlineRectCollector;
use crate::internal::scrollbar_orientation::ScrollbarOrientation;

fn FragmentLocalAffineTransform(
    transform: &AffineTransform,
    fragment_offset: PhysicalOffset,
) -> TransformMatrix {
    let x = Number(fragment_offset.left);
    let y = Number(fragment_offset.top);
    let mut output = TransformMatrix::default();
    output.values[0] = transform.A();
    output.values[1] = transform.B();
    output.values[4] = transform.C();
    output.values[5] = transform.D();
    // T(-fragment_offset) * transform * T(fragment_offset).
    output.values[12] = transform.A() * x + transform.C() * y + transform.E() - x;
    output.values[13] = transform.B() * x + transform.D() * y + transform.F() - y;
    output
}

/// TextFragmentPainter's SVG text inputs (core/paint/
/// text_fragment_painter.cc:404-444, SvgTextPaintState), computed from the
/// item's live SvgFragmentData when Paint reads them; nothing is retained.
#[inline(never)]
pub(crate) fn ComputeSvgTextPaintData(
    item: &FragmentItem,
    fragment_rect: PhysicalRect,
) -> Option<SvgTextPaintData> {
    let svg = item.GetSvgFragmentData();
    if svg.is_null() {
        return None;
    }
    let svg = unsafe { &*svg };
    let scaling_factor = item.SvgScalingFactor();
    assert!(scaling_factor.is_finite() && scaling_factor > 0.0);
    assert!(svg.length_adjust_scale.is_finite() && svg.length_adjust_scale > 0.0);
    // TextFragmentPainter uses the parent SVG visual rect, not this inline
    // fragment's pre-textPath box (core/paint/text_fragment_painter.cc:422-431).
    let parent = unsafe { &*item.GetLayoutObject() }.Parent();
    assert!(!parent.is_null());
    // The SVG queries stay callable after the pass (ResidentSvgSupport).
    let visual_rect = LayoutPassScope::ResidentSvgSupport()
        .text_visual_rect
        .expect("SVG text visual bounds query is not installed")(unsafe { &*parent });
    let mut output = SvgTextPaintData {
        visual_rect: FragmentPaintRect {
            offset: Offset {
                x: f64::from(visual_rect.x()) - Number(fragment_rect.offset.left),
                y: f64::from(visual_rect.y()) - Number(fragment_rect.offset.top),
            },
            size: Size {
                width: f64::from(visual_rect.width()),
                height: f64::from(visual_rect.height()),
            },
        },
        glyph_origin: Offset {
            x: svg.rect.x() as f64 - Number(fragment_rect.offset.left),
            y: svg.rect.y() as f64 - Number(fragment_rect.offset.top),
        },
        untransformed_size: Size {
            width: (svg.rect.width() / svg.length_adjust_scale) as f64,
            height: svg.rect.height() as f64,
        },
        scaling_factor: scaling_factor as f64,
        ..SvgTextPaintData::default()
    };
    let transform = item.BuildSvgTransformForPaint();
    output.has_transform = scaling_factor != 1.0 || !transform.IsIdentity();
    output.local_transform = FragmentLocalAffineTransform(&transform, fragment_rect.offset);
    output.hidden = item.IsHiddenForPaint();
    Some(output)
}

pub(crate) fn ExportStitchedDecorationData(
    box_fragment: &PhysicalBoxFragment,
) -> Option<StitchedDecorationData> {
    let object = box_fragment.GetLayoutObject();
    if box_fragment.IsInlineBox()
        || box_fragment.IsOnlyForNode()
        || object.is_null()
        || !unsafe { &*object }.IsBox()
        || unsafe { &*object }.IsFieldset()
        || box_fragment.Style().BoxDecorationBreak() != EBoxDecorationBreak::kSlice
    {
        return None;
    }

    if box_fragment.IsTable() {
        let writing_direction = box_fragment.Style().GetWritingDirection();
        let mut stitched_grid = layout_geometry::geometry::logical_rect::LogicalRect::default();
        let mut current_grid = layout_geometry::geometry::logical_rect::LogicalRect::default();
        let mut stitched_block_size = LayoutUnit::default();
        let mut has_grid = false;
        let mut found_current = false;
        let layout_box = To::<LayoutBox>(object);
        for fragment in unsafe { &*layout_box }.PhysicalFragments() {
            let mut grid = fragment.TableGridRect();
            grid.offset.block_offset += stitched_block_size;
            if !has_grid {
                stitched_grid = grid;
                has_grid = true;
            } else {
                stitched_grid.Unite(&grid);
            }
            if std::ptr::eq(fragment, box_fragment) {
                current_grid = grid;
                found_current = true;
            }
            stitched_block_size += LogicalFragment::new(writing_direction, fragment).BlockSize();
        }
        if !has_grid || !found_current {
            return None;
        }
        current_grid.offset -= stitched_grid.offset;
        let stitched_converter =
            WritingModeConverter::from_logical_size(writing_direction, stitched_grid.size);
        let current_in_stitched = stitched_converter.ToPhysicalRect(current_grid);
        let fragment_converter = WritingModeConverter::new(writing_direction, box_fragment.Size());
        let local_grid = fragment_converter.ToPhysicalRect(box_fragment.TableGridRect());
        let stitched_size = stitched_converter.ToPhysicalSize(stitched_grid.size);
        return Some(StitchedDecorationData {
            fragment_origin: Offset {
                x: Number(local_grid.offset.left),
                y: Number(local_grid.offset.top),
            },
            fragment_offset: Offset {
                x: Number(current_in_stitched.offset.left),
                y: Number(current_in_stitched.offset.top),
            },
            size: Size {
                width: Number(stitched_size.width),
                height: Number(stitched_size.height),
            },
        });
    }

    let mut stitched_size = PhysicalSize::default();
    let stitched_offset = OffsetInStitchedFragments(box_fragment, &mut stitched_size);
    Some(StitchedDecorationData {
        fragment_offset: Offset {
            x: Number(stitched_offset.left),
            y: Number(stitched_offset.top),
        },
        size: Size {
            width: Number(stitched_size.width),
            height: Number(stitched_size.height),
        },
        ..StitchedDecorationData::default()
    })
}

/// Export FragmentPainter::PaintOutline's source geometry while the canonical
/// PhysicalBoxFragment and the exact style selected for painting are both
/// available. Paint cannot reconstruct descendant/anchor outline rects from
/// the flattened fragment tree.
#[inline(never)]
pub(crate) fn ExportSelfOutlineGeometry(
    box_fragment: &PhysicalBoxFragment,
    style_to_use: &StyleComputedStyle,
) -> Option<SelfOutlinePaintData> {
    if !style_to_use.HasOutline() {
        return None;
    }

    let mut collector = VectorOutlineRectCollector::default();
    let mut info = LayoutOutlineInfo::default();
    box_fragment.AddSelfOutlineRects(
        PhysicalOffset::default(),
        style_to_use.OutlineRectsShouldIncludeBlockInkOverflow(),
        &mut collector,
        Some(&mut info),
    );
    Some(SelfOutlinePaintData {
        rects: collector
            .TakeRects()
            .into_iter()
            .map(|rect| FragmentPaintRect {
                offset: Offset {
                    x: Number(rect.offset.left),
                    y: Number(rect.offset.top),
                },
                size: Size {
                    width: Number(rect.size.width),
                    height: Number(rect.size.height),
                },
            })
            .collect(),
        width: f64::from(info.width),
        offset: f64::from(info.offset),
    })
}

/// A sliced inline box's strip, computed when Paint reads it
/// (ViewStitchedDecoration) from the live inline cursor over the object's
/// fragment items; nothing is stored on the Paint sidecar.
///
/// Source: core/paint/inline_box_fragment_painter.cc:39-53
/// (MayHaveMultipleFragmentItems), :277-311
/// (InlineBoxFragmentPainterBase::ComputeFragmentOffsetOnLine) and :313-333
/// (PaintRectForImageStrip): the fragment is one piece of a single strip
/// whose inline size is the sum of the object's box fragments, offset by the
/// inline size of the fragments before it (after it, for RTL).
pub(crate) fn ExportInlineStitchedDecorationData(
    item: &FragmentItem,
) -> Option<StitchedDecorationData> {
    if item.Type() != ItemType::kBox {
        return None;
    }
    let box_fragment = unsafe { item.BoxFragment().as_ref() }?;
    let object = unsafe { item.GetLayoutObject().as_ref() }?;
    // MayHaveMultipleFragmentItems: a single item is its own strip.
    if item.IsFirstForNode() && item.IsLastForNode() && !object.IsInsideMulticol() {
        return None;
    }
    let style = box_fragment.Style();
    // inline_box_fragment_painter.cc:526-529: a cloned decoration paints
    // each fragment on its own.
    if style.BoxDecorationBreak() != EBoxDecorationBreak::kSlice {
        return None;
    }
    let writing_direction = style.GetWritingDirection();
    let mut cursor = crate::inline_cursor::InlineCursor::default();
    cursor.MoveToLayoutObject(object);
    let mut before = LayoutUnit::default();
    let mut after = LayoutUnit::default();
    let mut before_self = true;
    let mut boxes = 0usize;
    while cursor.IsNotNull() {
        if std::ptr::eq(cursor.CurrentItem(), item as *const FragmentItem) {
            before_self = false;
        } else if let Some(other) = unsafe { cursor.Current().BoxFragment().as_ref() } {
            let inline_size = LogicalFragment::new(writing_direction, other).InlineSize();
            if before_self {
                before += inline_size;
            } else {
                after += inline_size;
            }
        }
        boxes += 1;
        cursor.MoveToNextForSameLayoutObject();
    }
    // The item is not in its object's chain (not the resident result), or
    // it is the object's only box: no strip.
    if before_self || boxes < 2 {
        return None;
    }
    let total_width =
        before + after + LogicalFragment::new(writing_direction, box_fragment).InlineSize();
    // The fragments were visited in physical order; swap for RTL.
    let offset_on_line = if style.Direction() == foundation::TextDirection::kLtr {
        before
    } else {
        after
    };
    let own_size = box_fragment.Size();
    Some(if style.IsHorizontalWritingMode() {
        StitchedDecorationData {
            fragment_offset: Offset {
                x: Number(offset_on_line),
                y: 0.0,
            },
            size: Size {
                width: Number(total_width),
                height: Number(own_size.height),
            },
            ..StitchedDecorationData::default()
        }
    } else {
        StitchedDecorationData {
            fragment_offset: Offset {
                x: 0.0,
                y: Number(offset_on_line),
            },
            size: Size {
                width: Number(own_size.width),
                height: Number(total_width),
            },
            ..StitchedDecorationData::default()
        }
    })
}

/// LayoutVideo display mode can change without a new physical fragment.
/// Re-read the same native replaced geometry at the paint-only commit too.
pub(crate) fn ExportReplacedContentPaintData(
    replaced: *const LayoutReplaced,
) -> ReplacedContentPaintData {
    let rect = unsafe { &*replaced }.ReplacedContentRect();
    ReplacedContentPaintData {
        offset: Offset {
            x: Number(rect.offset.left),
            y: Number(rect.offset.top),
        },
        size: Size {
            width: Number(rect.size.width),
            height: Number(rect.size.height),
        },
        respects_css_overflow: unsafe { &*replaced }.RespectsCSSOverflow(),
        clips_to_content_box: unsafe { &*replaced }.ClipsToContentBox(),
        is_svg_root: unsafe { &*replaced }.IsSVGRoot(),
        is_image: unsafe { &*replaced }.IsImage(),
        is_canvas: unsafe { &*replaced }.IsCanvas(),
        draws_background_onto_content_layer: unsafe { &*replaced }
            .DrawsBackgroundOntoContentLayer(),
        is_media: unsafe { &*replaced }.IsMedia(),
        is_video: unsafe { &*replaced }.IsVideo(),
        video_uses_poster: unsafe { &*replaced }.IsVideo()
            && unsafe { &*replaced.cast::<crate::internal::layout_replaced::LayoutVideo>() }
                .GetDisplayMode()
                == crate::internal::layout_replaced::VideoDisplayMode::Poster,
        video_would_taint_origin: unsafe { &*replaced }.IsVideo()
            && unsafe { &*replaced.cast::<crate::internal::layout_replaced::LayoutVideo>() }
                .ElementState()
                .would_taint_origin,
        is_layout_embedded_content: unsafe { &*replaced }.IsLayoutEmbeddedContent(),
        is_embedded_object: unsafe { &*replaced }.IsEmbeddedObject(),
    }
}

/// Source: core/paint/paint_property_tree_builder.cc:499-530
/// (NeedsScrollAndScrollTranslation). The LayoutBox of `box_fragment` when
/// it needs a local Scroll/ScrollTranslation pair, else `None`. Paint asks
/// this decision (and the scroll origin) per box and phase, as Chromium reads
/// `properties->ScrollTranslation()` and `box.ScrollOrigin()` directly
/// (scoped_paint_state.cc:143-150); it must not materialize the complete
/// ScrollContainerPaintData for that.
pub(crate) fn LiveScrollContainerBox(box_fragment: &PhysicalBoxFragment) -> Option<&LayoutBox> {
    let layout_box = unsafe { DynamicTo::<LayoutBox>(box_fragment.GetLayoutObject()).as_ref() }?;
    let object = unsafe { &*box_fragment.GetLayoutObject() };
    let area = layout_box.GetScrollableArea();
    // Source: core/paint/paint_property_tree_builder.cc:499-530.
    // Export the source decision itself by materializing ScrollContainer
    // data whenever Blink needs the Scroll/ScrollTranslation pair. Paint
    // must not reconstruct it from CSS overflow or current geometry.
    let needs_local_scroll = if object.IsOverscrollContainer() {
        true
    } else if !layout_box.IsScrollContainer() {
        false
    } else if object.IsGlobalRootScroller() {
        // Rechrom always has an accelerated compositor for a live page.
        true
    } else {
        // Source: core/paint/paint_property_tree_builder.cc:516-530.
        // A LayoutBox that needs Scroll/ScrollTranslation must already
        // own its PaintLayerScrollableArea.  Chromium CHECKs this owner;
        // silently dropping the scroll node here creates a second,
        // geometry-derived lifecycle.
        assert!(!area.is_null());
        let area = unsafe { &*area };
        let position = area.ScrollPosition();
        let offset = area.GetScrollOffset();
        layout_box.ScrollsOverflow()
            || position.x() != 0.0
            || position.y() != 0.0
            || offset.x() != 0.0
            || offset.y() != 0.0
            || !area.CanPropagateScroll()
    };
    (layout_box.IsLayoutView() || needs_local_scroll).then_some(layout_box)
}

/// The scroll origin of a box that needs a local scroll node
/// (`LiveScrollContainerBox`); the same value `LiveScrollContainer` exports
/// as `scroll_origin` (PaintLayerScrollableArea::ScrollOrigin).
pub(crate) fn LiveScrollOrigin(box_fragment: &PhysicalBoxFragment) -> Option<Offset> {
    let layout_box = LiveScrollContainerBox(box_fragment)?;
    let area = layout_box.GetScrollableArea();
    assert!(!area.is_null());
    let origin = unsafe { &*area }.ScrollOrigin();
    Some(Offset {
        x: origin.x() as f64,
        y: origin.y() as f64,
    })
}

/// Source: core/paint/paint_property_tree_builder.cc:499-530,3574-3614.
/// The Scroll/ScrollTranslation inputs of a scroll container, read from the
/// LayoutBox and its PaintLayerScrollableArea (stage 3 of the borrowed-view
/// boundary); `None` when the box needs no local scroll node.
pub(crate) fn LiveScrollContainer(
    box_fragment: &PhysicalBoxFragment,
) -> Option<ScrollContainerPaintData> {
    let layout_box = LiveScrollContainerBox(box_fragment)?;
    let area = layout_box.GetScrollableArea();
    {
        // Source: core/paint/paint_property_tree_builder.cc:3574-3614.
        // UpdateScrollNode consumes the retained ScrollableArea directly;
        // it never manufactures scroll state from the exported clip or
        // fragment geometry.
        assert!(!area.is_null());
        let area = unsafe { &*area };
        let clip = layout_box.OverflowClipRectForScrollNode();
        let minimum = area.MinimumScrollOffsetInt();
        let maximum = area.MaximumScrollOffsetInt();
        let minimum_scroll_offset = Offset {
            x: minimum.x() as f64,
            y: minimum.y() as f64,
        };
        let maximum_scroll_offset = Offset {
            x: maximum.x() as f64,
            y: maximum.y() as f64,
        };
        let horizontal = area.UserInputScrollable(ScrollbarOrientation::kHorizontalScrollbar);
        let vertical = area.UserInputScrollable(ScrollbarOrientation::kVerticalScrollbar);
        let scrolling_background_client = area.GetScrollingBackgroundDisplayItemClient();
        // Source: core/paint/paint_layer_scrollable_area.cc:3407-3418 and
        // core/paint/box_fragment_painter.cc:1408-1411. Preserve the
        // source pixel-snapped visual rect separately from the enlarged
        // scrolling background paint rect.
        let paint_offset = layout_box.FirstFragment().PaintOffset();
        let rect = area.ScrollingBackgroundVisualRect(&paint_offset);
        let scrolling_background_visual_rect = FragmentPaintRect {
            offset: Offset {
                x: rect.x() as f64 - Number(paint_offset.left),
                y: rect.y() as f64 - Number(paint_offset.top),
            },
            size: Size {
                width: rect.width() as f64,
                height: rect.height() as f64,
            },
        };
        let origin = area.ScrollOrigin();
        let position = area.ScrollPosition();
        let scroll_origin = Offset {
            x: origin.x() as f64,
            y: origin.y() as f64,
        };
        let scroll_position = Offset {
            x: position.x() as f64,
            y: position.y() as f64,
        };
        let scroll_snap_type = layout_box.StyleRef().GetScrollSnapType();
        let scroll_snap_axis = match scroll_snap_type.axis {
            layout_style::style::scroll_snap_data::cc::SnapAxis::kBoth => {
                ScrollSnapAxisPaintData::Both
            }
            layout_style::style::scroll_snap_data::cc::SnapAxis::kX => {
                ScrollSnapAxisPaintData::X
            }
            layout_style::style::scroll_snap_data::cc::SnapAxis::kY => {
                ScrollSnapAxisPaintData::Y
            }
            layout_style::style::scroll_snap_data::cc::SnapAxis::kBlock => {
                ScrollSnapAxisPaintData::Block
            }
            layout_style::style::scroll_snap_data::cc::SnapAxis::kInline => {
                ScrollSnapAxisPaintData::Inline
            }
            layout_style::style::scroll_snap_data::cc::SnapAxis::kPair => {
                ScrollSnapAxisPaintData::Pair
            }
        };
        let scroll_snap_strictness = match scroll_snap_type.strictness {
            layout_style::style::scroll_snap_data::cc::SnapStrictness::kProximity => {
                ScrollSnapStrictnessPaintData::Proximity
            }
            layout_style::style::scroll_snap_data::cc::SnapStrictness::kMandatory => {
                ScrollSnapStrictnessPaintData::Mandatory
            }
        };
        return Some(ScrollContainerPaintData {
            prefers_non_composited_scrolling: Some(area.PrefersNonCompositedScrolling()),
            scroll_snap_type: Some(ScrollSnapTypePaintData {
                is_none: scroll_snap_type.is_none,
                axis: scroll_snap_axis,
                strictness: scroll_snap_strictness,
            }),
            background_needs_repaint_on_scroll: Some(area.BackgroundNeedsRepaintOnScroll()),
            // Source: core/paint/paint_layer_scrollable_area.cc:2515-2538.
            scrollable_axes: if !layout_box.IsScrollContainer() {
                [false, false]
            } else if layout_box.IsLayoutView() {
                [true, true]
            } else {
                [
                    layout_box.StyleRef().IsOverflowValueScrollableX(),
                    layout_box.StyleRef().IsOverflowValueScrollableY(),
                ]
            },
            compositor_element_id: area.GetScrollElementId(),
            scroll_origin,
            scroll_position,
            container_rect: FragmentPaintRect {
                offset: Offset {
                    x: Number(clip.offset.left),
                    y: Number(clip.offset.top),
                },
                size: Size {
                    width: Number(clip.size.width),
                    height: Number(clip.size.height),
                },
            },
            scrolling_background_visual_rect,
            minimum_scroll_offset,
            maximum_scroll_offset,
            user_scrollable_horizontal: horizontal,
            user_scrollable_vertical: vertical,
            scrolling_background_client_id: scrolling_background_client.Id() as u64,
            scrolling_background_client_invalidation_reason: Some(
                scrolling_background_client.GetPaintInvalidationReason(),
            ),
            scrolling_background_client_is_cacheable: scrolling_background_client.IsCacheable(),
            scrolling_background_client_is_just_created: std::cell::Cell::new(
                scrolling_background_client.IsJustCreated(),
            ),
        });
    }
    None
}

/// A LayoutBox's scroll size (ScrollWidth/Height), CSSOM client size (the
/// layout viewport for the root, else the padding box) and ScrollsOverflow,
/// read from the box as Chromium's painters and CSSOM do. Extracted SVG
/// shapes/containers report empty sizes.
pub(crate) fn LiveScrollGeometry(layout_box: &LayoutBox) -> (Size, Option<Size>, bool) {
    let object: &LayoutObject = layout_box;
    let mut scroll_size = Size {
        width: Number(layout_box.ScrollWidth()),
        height: Number(layout_box.ScrollHeight()),
    };
    // CSSOM View client geometry is not FragmentPaintData's paint content size.
    // Element::clientWidth/Height read the layout viewport for the root,
    // otherwise the source padding box (which excludes classic bars).
    let client_size = if layout_box.IsLayoutView() {
        let view = unsafe { &*To::<LayoutView>(object as *const LayoutObject) };
        let size = view.GetLayoutSize(
            crate::internal::scroll_types::IncludeScrollbarsInRect::kExcludeScrollbars,
        );
        Size {
            width: size.width() as f64,
            height: size.height() as f64,
        }
    } else {
        let size = if layout_box.IsTable() {
            layout_box.StitchedSize()
        } else {
            layout_box.PhysicalPaddingBoxRect().size
        };
        Size {
            width: Number(size.width),
            height: Number(size.height),
        }
    };
    let mut client_size = Some(client_size);
    let scrolls_overflow = layout_box.ScrollsOverflow();
    // Node::GetLayoutBox uses the source class hierarchy. Extracted SVG
    // shapes/containers share LayoutBox storage but are not CSS boxes;
    // SVGRoot and SVGBlock subclasses (text/foreignObject) really are.
    if object.IsSVG()
        && !object.IsSVGRoot()
        && !object.IsSVGText()
        && !object.IsSVGForeignObject()
    {
        client_size = Some(Size::default());
        scroll_size = Size::default();
    }
    (scroll_size, client_size, scrolls_overflow)
}

/// `LiveScrollGeometry(layout_box).0` alone: LayoutBox::ScrollWidth/Height,
/// as ViewPainter reads them for the document rect (view_painter.cc:126-135),
/// without the CSSOM client size or ScrollsOverflow.
pub(crate) fn LiveScrollSize(layout_box: &LayoutBox) -> Size {
    let object: &LayoutObject = layout_box;
    if object.IsSVG()
        && !object.IsSVGRoot()
        && !object.IsSVGText()
        && !object.IsSVGForeignObject()
    {
        return Size::default();
    }
    Size {
        width: Number(layout_box.ScrollWidth()),
        height: Number(layout_box.ScrollHeight()),
    }
}
