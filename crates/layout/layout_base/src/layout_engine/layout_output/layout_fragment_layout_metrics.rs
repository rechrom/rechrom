// CSSOM layout metrics are read-only projections of source fragment geometry.
// Keep scroll-range and metric computation in a fragment-owned sampling domain.

use super::*;

/// The box whose scroll and client metrics a node's CSSOM scroll APIs read.
/// For the document element (the scrolling element in standards mode),
/// Element::clientWidth/Height read the LayoutView's layout size,
/// scrollWidth/Height its LayoutViewport contents size and scrollLeft/Top
/// the window's scroll offset (element.cc clientWidth, scrollWidth,
/// scrollTop: `GetDocument().ScrollingElementNoLayout() == this`): the
/// LayoutView, the html box's parent, owns that viewport scroller. Every
/// other box reads its own.
pub(super) fn ScrollMetricsBox<'a>(object: &'a LayoutObject) -> Option<&'a LayoutBox> {
    if object.IsDocumentElementBox() {
        // The document element's box is the LayoutView's child.
        return unsafe { DynamicTo::<LayoutBox>(object.Parent() as *const LayoutObject).as_ref() };
    }
    unsafe { DynamicTo::<LayoutBox>(object as *const _).as_ref() }
}

#[inline(never)]
pub(super) fn scroll_range(node: &LayoutNode<'_>) -> LayoutScrollRange {
    let _scope = LayoutPassScope::new(
        &node.output.engine.algorithms_,
        &node.output.engine.objects_,
    );
    let Some(box_) = ScrollMetricsBox(node.object) else {
        return LayoutScrollRange::default();
    };
    let area = box_.GetScrollableArea();
    if let Some(area) = unsafe { area.as_ref() } {
        let lo = area.MinimumScrollOffsetInt();
        let hi = area.MaximumScrollOffsetInt();
        return LayoutScrollRange {
            minimum: crate::internal::layout_input::Offset {
                x: lo.x() as f64,
                y: lo.y() as f64,
            },
            maximum: crate::internal::layout_input::Offset {
                x: hi.x() as f64,
                y: hi.y() as f64,
            },
        };
    }
    let clip = box_.OverflowClipRectForScrollNode();
    LayoutScrollRange {
        maximum: crate::internal::layout_input::Offset {
            x: (box_.ScrollWidth().ToDouble() - clip.size.width.ToDouble()).max(0.),
            y: (box_.ScrollHeight().ToDouble() - clip.size.height.ToDouble()).max(0.),
        },
        ..Default::default()
    }
}

#[inline(never)]
pub(super) fn metric(node: &LayoutNode<'_>, metric: LayoutMetric) -> Option<f64> {
    use LayoutMetric::*;
    let _scope = LayoutPassScope::new(
        &node.output.engine.algorithms_,
        &node.output.engine.objects_,
    );
    let zoom = node.object.StyleRef().EffectiveZoom();
    let unzoom = |v: f64| {
        if zoom == 1. {
            v
        } else {
            (v as f32 / zoom) as f64
        }
    };
    let integer = |v: f64| unzoom(v).round();
    if node.object.IsLayoutInline() && !node.object.IsSVG() {
        let inline = unsafe { &*DynamicTo::<LayoutInline>(node.object as *const _) };
        let bounds = inline.ClientRectsInContainers().bounds;
        return match metric {
            OffsetWidth => Some(integer(bounds.size.width.ToDouble())),
            OffsetHeight => Some(integer(bounds.size.height.ToDouble())),
            OffsetLeft => Some(integer(bounds.offset.left.ToDouble())),
            OffsetTop => Some(integer(bounds.offset.top.ToDouble())),
            // Not a LayoutBox: getComputedStyle keeps the computed value.
            ContentWidth | ContentHeight | BorderBoxWidth | BorderBoxHeight | MarginTop
            | MarginRight | MarginBottom | MarginLeft | PaddingTop | PaddingRight
            | PaddingBottom | PaddingLeft | GridTrackCount { .. } | GridTrackSize { .. } => None,
            _ => Some(0.),
        };
    }
    // computed_style_utils.cc:2121-2246 ValueForGridTrackList: a grid
    // container's resolved track list is its used track sizes.
    if let GridTrackCount { columns } | GridTrackSize { columns, .. } = metric {
        let sizes = crate::block_virtual_dispatch::GridTrackSizesForComputedStyle(
            node.object as *const LayoutObject,
            columns,
        )?;
        return match metric {
            GridTrackSize { index, .. } => sizes.get(index).map(|size| unzoom(size.ToDouble())),
            _ => Some(sizes.len() as f64),
        };
    }
    let Some(box_) = (unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref() }) else {
        return Some(0.);
    };
    // longhands_custom.cc:6796-6866 / 7964-8038: MarginOutsets and
    // ComputedPaddingOutsets of the box, divided by EffectiveZoom
    // (ZoomAdjustedPixelValue).
    match metric {
        MarginTop | MarginRight | MarginBottom | MarginLeft => {
            let margins = box_.MarginOutsets();
            return Some(unzoom(
                match metric {
                    MarginTop => margins.top,
                    MarginRight => margins.right,
                    MarginBottom => margins.bottom,
                    _ => margins.left,
                }
                .ToDouble(),
            ));
        }
        PaddingTop | PaddingRight | PaddingBottom | PaddingLeft => {
            let padding = box_.ComputedPaddingOutsets();
            return Some(unzoom(
                match metric {
                    PaddingTop => padding.top,
                    PaddingRight => padding.right,
                    PaddingBottom => padding.bottom,
                    _ => padding.left,
                }
                .ToDouble(),
            ));
        }
        _ => {}
    }
    let Some(fragment) = box_.PhysicalFragments().into_iter().next() else {
        return Some(0.);
    };
    let size = fragment.Size();
    // LayoutBoxModelObject::OffsetWidth/Height consume this source bounding
    // box, not just the first physical fragment's dimensions.
    // cpp: core/layout/layout_box.cc:4646-4672.
    let bounds = if matches!(metric, OffsetWidth | OffsetHeight) {
        offset_bounds(box_)
    } else {
        PhysicalRect::default()
    };
    let padding = box_.PhysicalPaddingBoxRect();
    let css_box = !(node.object.IsSVG()
        && !node.object.IsSVGRoot()
        && !node.object.IsSVGText()
        && !node.object.IsSVGForeignObject());
    // The document element's client and scroll metrics are the viewport's.
    let scroller = ScrollMetricsBox(node.object).unwrap_or(box_);
    let client = if !css_box {
        PhysicalSize::default()
    } else if scroller.IsLayoutView() {
        let view = unsafe {
            &*(scroller as *const LayoutBox as *const crate::internal::layout_view::LayoutView)
        };
        let size = view.GetLayoutSize(
            crate::internal::scroll_types::IncludeScrollbarsInRect::kExcludeScrollbars,
        );
        PhysicalSize::new(
            foundation::LayoutUnit::from_signed(size.width()),
            foundation::LayoutUnit::from_signed(size.height()),
        )
    } else if box_.IsTable() {
        box_.StitchedSize()
    } else {
        padding.size
    };
    let insets = fragment.Borders() + fragment.Padding();
    Some(match metric {
        OffsetWidth => integer(bounds.size.width.ToDouble()),
        OffsetHeight => integer(bounds.size.height.ToDouble()),
        OffsetLeft => integer(box_.PhysicalLocation().left.ToDouble()),
        OffsetTop => integer(box_.PhysicalLocation().top.ToDouble()),
        ClientWidth => integer(client.width.ToDouble()),
        ClientHeight => integer(client.height.ToDouble()),
        ClientLeft => {
            if css_box {
                integer(padding.offset.left.ToDouble())
            } else {
                0.
            }
        }
        ClientTop => {
            if css_box {
                integer(padding.offset.top.ToDouble())
            } else {
                0.
            }
        }
        ScrollWidth => {
            if css_box {
                integer(scroller.ScrollWidth().ToDouble())
            } else {
                0.
            }
        }
        ScrollHeight => {
            if css_box {
                integer(scroller.ScrollHeight().ToDouble())
            } else {
                0.
            }
        }
        ContentWidth => unzoom(
            (size.width - insets.HorizontalSum())
                .ClampNegativeToZero()
                .ToDouble(),
        ),
        ContentHeight => unzoom(
            (size.height - insets.VerticalSum())
                .ClampNegativeToZero()
                .ToDouble(),
        ),
        BorderBoxWidth => unzoom(size.width.ToDouble()),
        BorderBoxHeight => unzoom(size.height.ToDouble()),
        MinimumScrollLeft => unzoom(scroll_range(node).minimum.x),
        MaximumScrollLeft => unzoom(scroll_range(node).maximum.x),
        MinimumScrollTop => unzoom(scroll_range(node).minimum.y),
        MaximumScrollTop => unzoom(scroll_range(node).maximum.y),
        // The box's own PaintLayerScrollableArea owns the offset
        // (Element::scrollLeft / scrollTop, element.cc:2678-2690, read it
        // there); a box without one has none.
        ScrollOffsetLeft | ScrollOffsetTop => unsafe { scroller.GetScrollableArea().as_ref() }
            .map_or(0., |area| {
                let offset = area.GetScrollOffset();
                f64::from(if matches!(metric, ScrollOffsetLeft) {
                    offset.x()
                } else {
                    offset.y()
                })
            }),
        MarginTop | MarginRight | MarginBottom | MarginLeft | PaddingTop | PaddingRight
        | PaddingBottom | PaddingLeft | GridTrackCount { .. } | GridTrackSize { .. } => {
            unreachable!("answered above")
        }
    })
}

// LayoutBox::OffsetWidth/Height, core/layout/layout_box.cc:4646-4672. Both
// CSSOM and native media slider queries use this original fragment union.
fn offset_bounds(box_: &LayoutBox) -> PhysicalRect {
    let mut bounds = PhysicalRect::default();
    let mut first: Option<&PhysicalBoxFragment> = None;
    for fragment in box_.PhysicalFragments() {
        let offset = first.map_or(PhysicalOffset::default(), |first| {
            fragment.OffsetFromRootFragmentationContext()
                - first.OffsetFromRootFragmentationContext()
        });
        if first.is_none() {
            first = Some(fragment);
        }
        bounds.UniteEvenIfEmpty(&PhysicalRect::new(offset, fragment.Size()));
        if unsafe { fragment.GetBreakToken().as_ref() }.is_some_and(|token| token.IsAtBlockEnd()) {
            break;
        }
    }
    bounds
}
pub(super) fn native_offset_width(node: &LayoutNode<'_>) -> Option<foundation::LayoutUnit> {
    let _scope = LayoutPassScope::new(
        &node.output.engine.algorithms_,
        &node.output.engine.objects_,
    );
    if node.object.IsLayoutInline() && !node.object.IsSVG() {
        let inline = unsafe { &*DynamicTo::<LayoutInline>(node.object as *const _) };
        return Some(inline.ClientRectsInContainers().bounds.size.width);
    }
    let box_ = unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref() }?;
    Some(offset_bounds(box_).size.width)
}
