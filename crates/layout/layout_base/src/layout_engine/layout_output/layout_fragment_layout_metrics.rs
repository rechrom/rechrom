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
    let _scope = node.output.engine.NativeScrollPassScope();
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

fn unzoom(value: f64, zoom: f32) -> f64 {
    if zoom == 1. { value } else { (value as f32 / zoom) as f64 }
}

// Blink computed_style_utils.cc:2121-2259. Read placement and lengths
// together so no subsequent lifecycle update can change their indices.
pub(super) fn grid_tracks(
    node: &LayoutNode<'_>,
    direction: layout_style::style::grid_enums::GridTrackSizingDirection,
) -> Option<layout_style::style::computed_grid_track_list::UsedGridTracks> {
    use layout_style::style::computed_grid_track_list::UsedGridTracks;
    let _scope = node.output.engine.NativeScrollPassScope();
    let box_ = unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref()? };
    let tracks = box_.GridTrackMetricsForComputedStyle(direction)?;
    let zoom = node.object.StyleRef().EffectiveZoom();
    Some(UsedGridTracks {
        sizes: tracks.sizes.into_iter().map(|v| unzoom(v.ToDouble(), zoom)).collect(),
        start_offset: tracks.start_offset,
        auto_repeat_tracks: tracks.auto_repeat_tracks,
        subgrid_span: tracks.subgrid_span,
    })
}

#[inline(never)]
pub(super) fn metric(node: &LayoutNode<'_>, metric: LayoutMetric) -> Option<f64> {
    use LayoutMetric::*;
    let _scope = node.output.engine.NativeScrollPassScope();
    let zoom = node.object.StyleRef().EffectiveZoom();
    let unzoom = |v| unzoom(v, zoom);
    let integer = |v: f64| unzoom(v).round();
    // ComputedStyleUtils::UsedBoxSize (computed_style_utils.cc:2343-2391).
    // Query untransformed SVG user-space geometry before considering the
    // backing LayoutBox. Other SVG children retain the computed length.
    if let UsedBoxWidth | UsedBoxHeight = metric {
        let width = matches!(metric, UsedBoxWidth);
        if node.object.IsSVGChild() {
            let object = node.object;
            if !(object.IsSVGImage()
                || object.IsSVGForeignObject()
                || (object.IsSVGShape() && object.GetNode()?.LocalName() == "rect"))
            {
                return None;
            }
            let size = object.ObjectBoundingBox().size();
            let value = if width { size.width() } else { size.height() };
            // With the old SVG zoom model the box is already in CSS
            // pixels. Otherwise it includes EffectiveZoom like CSS boxes.
            return Some(if foundation::RuntimeEnabledFeatures::SvgNewZoomEnabled() {
                unzoom(f64::from(value))
            } else {
                f64::from(value)
            });
        }
        let box_ = unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref() }?;
        let value = if box_.StyleRef().BoxSizing() == style_values::EBoxSizing::kBorderBox {
            let size = box_.PhysicalBorderBoxRect().size;
            if width { size.width } else { size.height }
        } else {
            // Use computed padding even when the used padding differs
            // (e.g. tables with collapsed borders).
            let size = box_.PhysicalPaddingBoxRect().size;
            let padding = box_.ComputedPaddingOutsets();
            if width {
                size.width - padding.HorizontalSum()
            } else {
                size.height - padding.VerticalSum()
            }
        };
        return Some(unzoom(value.ToDouble()));
    }
    // ComputedStyleUtils::ReferenceBoxForTransform
    // (computed_style_utils.cc:3370-3379). Keep the zoomed dimensions
    // through matrix construction. ValueForTransform unzooms the matrix.
    if let TransformReferenceWidth | TransformReferenceHeight = metric {
        let size = if node.object.IsSVGChild() {
            node.object.SvgLayout()?.TransformReferenceBox(node.object).size()
        } else if let Some(box_) = unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref() } {
            let rect = box_.PhysicalBorderBoxRect();
            gfx::SizeF::new(rect.Width().ToFloat(), rect.Height().ToFloat())
        } else {
            gfx::SizeF::default()
        };
        return Some(f64::from(if matches!(metric, TransformReferenceWidth) {
            size.width()
        } else {
            size.height()
        }));
    }
    if let InsetTop | InsetRight | InsetBottom | InsetLeft = metric {
        return position_offset(node.object, metric).map(|inset| unzoom(inset));
    }
    if node.object.IsLayoutInline() && !node.object.IsSVG() {
        let inline = unsafe { &*DynamicTo::<LayoutInline>(node.object as *const _) };
        let bounds = inline.ClientRectsInContainers().bounds;
        // LayoutInline::OffsetLeft/Top (layout_inline.cc): the first line
        // box's top-left, adjusted to the offsetParent.
        let offset = || {
            AdjustedPositionRelativeTo(
                node.object,
                inline.FirstLineBoxTopLeft(),
                OffsetParent(node.object, None),
            )
        };
        return match metric {
            OffsetWidth => Some(integer(bounds.size.width.ToDouble())),
            OffsetHeight => Some(integer(bounds.size.height.ToDouble())),
            OffsetLeft => Some(integer(offset().left.ToDouble())),
            OffsetTop => Some(integer(offset().top.ToDouble())),
            // Not a LayoutBox: getComputedStyle keeps the computed value.
            ContentWidth | ContentHeight | BorderBoxWidth | BorderBoxHeight | MarginTop
            | MarginRight | MarginBottom | MarginLeft | PaddingTop | PaddingRight
            | PaddingBottom | PaddingLeft => None,
            _ => Some(0.),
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
        // LayoutBox::OffsetLeft/Top (layout_box.cc): PhysicalLocation
        // adjusted to the offsetParent (HTMLElement::offsetTopForBinding).
        OffsetLeft => integer(
            AdjustedPositionRelativeTo(node.object, box_.PhysicalLocation(), OffsetParent(node.object, None))
                .left
                .ToDouble(),
        ),
        OffsetTop => integer(
            AdjustedPositionRelativeTo(node.object, box_.PhysicalLocation(), OffsetParent(node.object, None))
                .top
                .ToDouble(),
        ),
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
        | PaddingBottom | PaddingLeft
        | UsedBoxWidth | UsedBoxHeight | TransformReferenceWidth | TransformReferenceHeight
        | InsetTop | InsetRight | InsetBottom | InsetLeft => {
            unreachable!("answered above")
        }
    })
}

/// ComputedStyleUtils::ValueForPositionOffset (computed_style_utils.cc:
/// 758-893) past its computed-value returns: the used inset of a positioned
/// layout object, in zoomed layout px (the caller unzooms it, as
/// ZoomAdjustedPixelValue does). `None` where Blink returns the computed value
/// (ZoomAdjustedPixelValueForLength(offset)): a non-positioned object, a fixed
/// offset, an out-of-flow box without fragments, a sticky side without a
/// constraint, a non-box relative percentage. A relative inline whose `auto`
/// offset faces a percentage is Blink's `auto` identifier, which the computed
/// `auto` serializes as too.
fn position_offset(object: &LayoutObject, metric: LayoutMetric) -> Option<f64> {
    use LayoutMetric::*;
    // computed_style_utils.cc:790-795: no positioned layout object.
    if !object.IsPositioned() {
        return None;
    }
    let style = object.StyleRef();
    let (offset, opposite, is_horizontal_property) = match metric {
        InsetLeft => (style.Left(), style.Right(), true),
        InsetRight => (style.Right(), style.Left(), true),
        InsetTop => (style.Top(), style.Bottom(), false),
        _ => (style.Bottom(), style.Top(), false),
    };
    // computed_style_utils.cc:797-800: fixed lengths resolve directly.
    if offset.IsFixed() {
        return None;
    }
    let box_ = unsafe { DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref() };
    // computed_style_utils.cc:803-835.
    if object.IsOutOfFlowPositioned() {
        let box_ = box_.expect("an out-of-flow positioned object is a LayoutBox");
        if box_.PhysicalFragmentCount() == 0 {
            return None;
        }
        // The insets are relative to the container's writing direction.
        let containing_block = unsafe { &*box_.ContainingBlock() };
        let insets = box_
            .OutOfFlowInsetsForGetComputedStyle()
            .ConvertToPhysical(containing_block.StyleRef().GetWritingDirection());
        let inset = match metric {
            InsetLeft => insets.left,
            InsetTop => insets.top,
            InsetRight => insets.right,
            _ => insets.bottom,
        };
        return Some(inset.ToDouble());
    }
    // computed_style_utils.cc:837-857.
    if object.IsStickyPositioned() {
        let model = unsafe {
            &*DynamicTo::<crate::internal::layout_box_model_object::LayoutBoxModelObject>(
                object as *const LayoutObject,
            )
        };
        let constraints = model.StickyConstraints();
        let inset = match metric {
            InsetLeft => constraints.LeftInsetForGetComputedStyle(),
            InsetTop => constraints.TopInsetForGetComputedStyle(),
            InsetRight => constraints.RightInsetForGetComputedStyle(),
            _ => constraints.BottomInsetForGetComputedStyle(),
        };
        return inset.map(|inset| inset.ToDouble());
    }
    debug_assert!(object.IsRelPositioned());
    let containing_block_size = |box_: &LayoutBox| {
        let containing_block = unsafe { &*box_.ContainingBlock() };
        if is_horizontal_property == containing_block.IsHorizontalWritingMode() {
            box_.ContainingBlockLogicalWidthForContent()
        } else {
            box_.ContainingBlockLogicalHeightForRelPositioned()
        }
    };
    // computed_style_utils.cc:861-871.
    if offset.IsPercent() || offset.IsCalculated() {
        let box_ = box_?;
        return Some(
            foundation::ValueForLength(offset, containing_block_size(box_)).ToDouble(),
        );
    }
    // computed_style_utils.cc:873-893.
    if offset.IsAuto() {
        // If e.g. left is auto and right is not auto, then left's computed
        // value is negative right.
        if opposite.IsAuto() {
            return Some(0.0);
        }
        if opposite.IsPercent() || opposite.IsCalculated() {
            // A relative inline: Blink's `auto` (its FIXME).
            let box_ = box_?;
            return Some(-f64::from(foundation::FloatValueForLength(
                opposite,
                containing_block_size(box_).ToDouble() as f32,
            )));
        }
        // DCHECK_EQ(opposite.GetType(), Length::Type::kFixed).
        return opposite.IsFixed().then(|| -f64::from(opposite.Pixels()));
    }
    None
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

/// The TreeScope of `node` as its shadow root's index, None for the
/// Document's own scope (Node::GetTreeScope).
fn TreeScopeOf(node: dom_node::LiveNode<'_>) -> Option<usize> {
    node.GetDocument().ContainingShadowRoot(node.Index())
}

/// Node::GetAncestorTreeScopes (node.cc): `base`'s TreeScope and each
/// ParentTreeScope (a shadow root's host's scope) up to the Document's.
fn AncestorTreeScopes(base: dom_node::LiveNode<'_>) -> Vec<Option<usize>> {
    let document = base.GetDocument();
    let mut scopes = Vec::new();
    let mut scope = TreeScopeOf(base);
    loop {
        scopes.push(scope);
        let Some(host) = scope.and_then(|root| document.ShadowHost(root)) else {
            break;
        };
        scope = document.ContainingShadowRoot(host);
    }
    scopes
}

/// LayoutObject::OffsetParent (layout_object.cc:4780-4842): the layout
/// object of the offsetParent element, None when the walk ends on a
/// non-element (the Document) or runs out. With `base`
/// (HTMLElement::unclosedOffsetParent) an ancestor whose node is closed
/// shadow hidden from `base` is skipped, only switching the fixed-position
/// mode; without it (Element::OffsetParent, the offsetTop/Left walk) every
/// ancestor counts.
fn OffsetParent<'a>(
    object: &'a LayoutObject,
    base: Option<dom_node::LiveNode<'_>>,
) -> Option<&'a LayoutObject> {
    // Spec: https://drafts.csswg.org/cssom-view-1/#dom-htmlelement-offsetparent
    if object.IsDocumentElement() || object.IsBody() {
        return None;
    }
    let mut in_position_fixed = object.IsFixedPositioned();
    let ancestor_tree_scopes = base.map(AncestorTreeScopes);
    let effective_zoom = object.StyleRef().EffectiveZoom();
    // The last ancestor with a node (Blink's `node`), whose node the walk
    // answers once it stops or runs out.
    let mut last: Option<&'a LayoutObject> = None;
    let mut ancestor = object.Parent();
    while let Some(current) = unsafe { ancestor.as_ref() } {
        ancestor = current.Parent();
        let Some(node) = current.GetNode() else {
            continue;
        };
        last = Some(current);
        // If |base| was provided, then we should not return an Element
        // which is closed shadow hidden from |base|. If we keep going up the
        // flat tree, then we will eventually get to a node which is not
        // closed shadow hidden from |base|.
        // https://github.com/w3c/csswg-drafts/issues/159
        if ancestor_tree_scopes
            .as_ref()
            .is_some_and(|scopes| !scopes.contains(&TreeScopeOf(node)))
        {
            // If a fixed position containing block is found within the
            // shadow tree, we should treat it as exiting the fixed position
            // mode.
            if current.CanContainFixedPositionObjects() {
                in_position_fixed = false;
            } else if current.IsFixedPositioned() {
                in_position_fixed = true;
            }
            continue;
        }
        if in_position_fixed {
            // If the computed value of the position property of ancestor is
            // fixed, and no ancestor establishes a fixed position containing
            // block, terminate this algorithm and return null.
            if current.CanContainFixedPositionObjects() {
                break;
            }
        } else {
            if current.CanContainAbsolutePositionObjects() {
                break;
            }
            if node.IsHTMLBodyElement() {
                break;
            }
            if !object.IsPositioned()
                && (node.IsHTMLElement("table")
                    || node.IsHTMLElement("td")
                    || node.IsHTMLElement("th"))
            {
                break;
            }
        }
        // Webkit specific extension where offsetParent stops at zoom level
        // changes.
        if effective_zoom != current.StyleRef().EffectiveZoom() {
            break;
        }
        in_position_fixed |= current.IsFixedPositioned();
    }
    // DynamicTo<Element>(node): the LayoutView's Document is none.
    last.filter(|current| current.GetNode().is_some_and(|node| node.IsElementNode()))
}

/// HTMLElement::unclosedOffsetParent (html_element.cc:4378-4387) after its
/// UpdateStyleAndLayoutForNode: LayoutObject::OffsetParent(this), the
/// element's node id.
pub(super) fn offset_parent(node: &LayoutNode<'_>) -> Option<u64> {
    let _scope = node.output.engine.NativeScrollPassScope();
    let base = node.object.GetNode();
    OffsetParent(node.object, base)?.GetNode().map(|parent| parent.Id())
}

/// LayoutBoxModelObject::AdjustedPositionRelativeTo
/// (layout_box_model_object.cc:782-838): `start_point` (the box's location
/// in its container, or an inline's first line box) mapped to the
/// offsetParent's padding edge; a non-positioned body offsetParent measures
/// from the initial containing block.
fn AdjustedPositionRelativeTo(
    object: &LayoutObject,
    start_point: PhysicalOffset,
    offset_parent: Option<&LayoutObject>,
) -> PhysicalOffset {
    if object.IsBody() || object.Parent().is_null() {
        return PhysicalOffset::default();
    }
    let mut reference_point = start_point;
    let Some(offset_parent) = offset_parent else {
        return reference_point;
    };
    if !offset_parent.IsBoxModelObject() {
        return reference_point;
    }
    let offset_parent_node = offset_parent.DOMNodeHandle();
    fn as_box(object: &LayoutObject) -> Option<&LayoutBox> {
        unsafe { DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref() }
    }
    if !object.IsOutOfFlowPositioned() {
        if object.IsStickyPositioned() {
            let model = unsafe {
                &*DynamicTo::<crate::internal::layout_box_model_object::LayoutBoxModelObject>(
                    object as *const LayoutObject,
                )
            };
            reference_point += model.StickyPositionOffset();
        }
        let mut current = object.Container();
        while let Some(container) = unsafe { current.as_ref() } {
            if container.DOMNodeHandle().is_some() && container.DOMNodeHandle() == offset_parent_node {
                break;
            }
            if let Some(container_box) = as_box(container) {
                reference_point += container_box.PhysicalLocation();
            }
            current = container.Container();
        }
        if offset_parent.IsBody() && !offset_parent.IsPositioned() {
            if let Some(body) = as_box(offset_parent) {
                reference_point += body.PhysicalLocation();
            }
        }
    } else if let Some(object_box) = as_box(object) {
        if object_box.NeedsAnchorPositionScrollAdjustment() {
            reference_point += object_box.AnchorPositionScrollTranslationOffset();
        }
    }
    if offset_parent.IsLayoutInline() {
        let inline = unsafe { &*DynamicTo::<LayoutInline>(offset_parent as *const LayoutObject) };
        reference_point -= inline.FirstLineBoxTopLeft();
    }
    if let Some(parent_box) = as_box(offset_parent) {
        if !parent_box.IsBody() {
            reference_point -= parent_box.BorderOutsets().Offset();
        }
    }
    reference_point
}

pub(super) fn native_offset_width(node: &LayoutNode<'_>) -> Option<foundation::LayoutUnit> {
    let _scope = node.output.engine.NativeScrollPassScope();
    if node.object.IsLayoutInline() && !node.object.IsSVG() {
        let inline = unsafe { &*DynamicTo::<LayoutInline>(node.object as *const _) };
        return Some(inline.ClientRectsInContainers().bounds.size.width);
    }
    let box_ = unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref() }?;
    Some(offset_bounds(box_).size.width)
}
