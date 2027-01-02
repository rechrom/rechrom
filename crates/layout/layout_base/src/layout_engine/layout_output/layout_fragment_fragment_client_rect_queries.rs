// Client-rect queries walk and transform the canonical fragment graph. Keep
// path search, coordinate projection and rect collection in one fragment-owned
// cost domain so profiles do not charge their self time to the output facade.

use super::*;

struct Step<'a> {
    fragment: &'a PhysicalBoxFragment,
    offset: PhysicalOffset,
}

#[inline(never)]
fn find_path<'a>(
    output: LayoutOutput<'a>,
    target: *const PhysicalBoxFragment,
) -> Option<Vec<Step<'a>>> {
    #[inline(never)]
    fn visit<'a>(
        fragment: &'a PhysicalBoxFragment,
        offset: PhysicalOffset,
        target: *const PhysicalBoxFragment,
        path: &mut Vec<Step<'a>>,
    ) -> bool {
        path.push(Step { fragment, offset });
        if std::ptr::eq(fragment, target) {
            return true;
        }
        for child in fragment.Children() {
            if !child.is_present() || !child.IsBox() {
                continue;
            }
            let box_ = unsafe { &*(child.get().cast::<PhysicalBoxFragment>()) };
            if visit(box_, child.Offset(), target, path) {
                return true;
            }
        }
        if let Some(items) = unsafe { fragment.Items().as_ref() } {
            for item in items.Items() {
                if item.Type() != crate::fragment_item::ItemType::kBox {
                    continue;
                }
                if let Some(box_) = unsafe { item.BoxFragment().as_ref() } {
                    if visit(box_, *item.OffsetInContainerFragment(), target, path) {
                        return true;
                    }
                }
            }
        }
        let object = fragment.GetLayoutObject();
        if let Some(object) = unsafe { object.as_ref() } {
            if object.IsSVGRoot() || (object.IsSVGContainer() && !object.IsSVGForeignObject()) {
                let mut child = object.SlowFirstChild();
                while let Some(object) = unsafe { child.as_ref() } {
                    let box_ = DynamicTo::<LayoutBox>(child);
                    if let Some(box_) = unsafe { box_.as_ref() } {
                        for fragment in box_.PhysicalFragments() {
                            if visit(fragment, box_.PhysicalLocation(), target, path) {
                                return true;
                            }
                        }
                    }
                    child = object.NextSibling();
                }
            }
        }
        path.pop();
        false
    }

    let root = DynamicTo::<LayoutBox>(output.engine.GetLayoutTree()?.Root() as *const _);
    let root = unsafe { root.as_ref() }?;
    let mut path = Vec::new();
    for fragment in root.PhysicalFragments() {
        if visit(fragment, PhysicalOffset::default(), target, &mut path) {
            return Some(path);
        }
    }
    None
}

#[inline(never)]
pub(super) fn transform_to_root(
    output: LayoutOutput<'_>,
    target: &PhysicalBoxFragment,
    in_contents: bool,
) -> Option<gfx::Transform> {
    let path = find_path(output, target)?;
    let mut world = gfx::Transform::default();
    for (index, step) in path.iter().enumerate() {
        let object = step.fragment.GetLayoutObject();
        let object = unsafe { object.as_ref() };
        let box_model = DynamicTo::<LayoutBoxModelObject>(step.fragment.GetLayoutObject());
        let box_model = unsafe { box_model.as_ref() };
        // LayoutView's fixed-position context is independent of its scroll.
        if object.is_some_and(|object| {
            unsafe { DynamicTo::<LayoutBox>(object as *const _).as_ref() }
                .is_some_and(|box_| box_.IsFixedToView(std::ptr::null()))
        }) {
            world = gfx::Transform::default();
        }
        let mut offset = step.offset;
        if let Some(model) = box_model {
            offset += model.StickyPositionOffset();
        }
        let mut svg_viewport = None;
        let mut svg_local = None;
        if let Some(object) = object.filter(|o| o.IsSVG()) {
            if let Some(svg) = object.SvgLayout() {
                (svg_local, svg_viewport, _) = svg.PaintGeometry(object);
            }
        }
        if let Some(matrix) = svg_local {
            world.PreConcat(&gfx::Transform::ColMajor(&matrix.values));
        }
        // LayoutSVGBlock maps its physical location inside the SVG transform
        // (layout_svg_block.cc:165-176). CSS box offsets remain outside CSS transforms.
        world.Translate3d(offset.left.ToFloat(), offset.top.ToFloat(), 0.);
        if let Some(object) = object.filter(|_| svg_local.is_none()) {
            if object.IsBox() && object.StyleRef().HasTransformRelatedProperty() {
                let size = step.fragment.Size();
                let mut local = gfx::Transform::default();
                object.StyleRef().ApplyTransformRectF::<LayoutBox>(
                    &mut local,
                    unsafe { DynamicTo::<LayoutBox>(object as *const _).as_ref() },
                    &gfx::RectF::new(
                        gfx::PointF::default(),
                        gfx::SizeF::new(size.width.ToFloat(), size.height.ToFloat()),
                    ),
                    ApplyTransformOperations::kIncludeTransformOperations,
                    ApplyTransformOrigin::kIncludeTransformOrigin,
                    ApplyMotionPath::kIncludeMotionPath,
                    ApplyIndependentTransformProperties::kIncludeIndependentTransformProperties,
                );
                world.PreConcat(&local);
            }
        }
        if index + 1 == path.len() && !in_contents {
            break;
        }
        if let Some(viewport) = svg_viewport {
            world.PreConcat(&gfx::Transform::ColMajor(
                &viewport.content_transform.values,
            ));
        }
        if let Some(object) = object {
            // The box's scrolled content offset, read from its
            // PaintLayerScrollableArea, the offset's only owner
            // (LayoutBox::ScrolledContentOffset, layout_box.cc).
            let area = unsafe { DynamicTo::<LayoutBox>(object as *const _).as_ref() }
                .map_or(std::ptr::null_mut(), |box_| box_.GetScrollableArea());
            if let Some(area) = unsafe { area.as_ref() } {
                let scroll_offset = area.GetScrollOffset();
                world.Translate3d(-scroll_offset.x(), -scroll_offset.y(), 0.);
            }
        }
    }
    Some(world)
}

/// SVGGraphicsElement::IsNonRendered, svg_graphics_element.cc: the object or
/// an ancestor up to the LayoutSVGRoot is a LayoutSVGHiddenContainer.
fn is_non_rendered(mut object: *const LayoutObject) -> bool {
    while let Some(current) = unsafe { object.as_ref() } {
        if current.IsSVGHiddenContainer() {
            return true;
        }
        if current.IsSVGRoot() {
            break;
        }
        object = current.Parent().cast_const();
    }
    false
}

/// Element::ClientQuads's SVG branch, element.cc:3342-3364: an SVG element
/// whose object is neither the LayoutSVGRoot nor a LayoutSVGForeignObject
/// answers with its ObjectBoundingBox mapped by LocalToAbsoluteQuad (the SVG
/// local-to-parent transforms, the root's LocalToBorderBoxTransform, then the
/// CSS container chain; SVGLayoutSupport::MapLocalToAncestor), and nothing
/// unless it is a rendered SVGGraphicsElement. `None`: not this branch; the
/// root and foreignObject take the AbsoluteQuads path.
pub(super) fn svg_client_quads(node: &LayoutNode<'_>) -> Option<Vec<gfx::QuadF>> {
    let object = node.object;
    // DynamicTo<SVGElement>(this): an element's own SVG LayoutObject (never
    // its SVG inline text), other than the root and foreignObject.
    if !object.IsSVGChild() || object.IsSVGForeignObject() || object.IsText() {
        return None;
    }
    let _scope = node.output.engine.NativeScrollPassScope();
    let mut quads = Vec::new();
    // DynamicTo<SVGGraphicsElement>(this). Every SVG object class that is
    // not a graphics element's (resources, gradient stops) is a hidden
    // container or inside one, so without a leased Document the
    // IsNonRendered walk alone gives the same answer.
    let graphics = object
        .GetNode()
        .map_or(true, |node| node.Data().IsSVGGraphicsElement());
    if graphics && !is_non_rendered(object as *const LayoutObject) {
        quads.push(object.LocalToAbsoluteQuad(
            &gfx::QuadF::from(object.ObjectBoundingBox()),
            crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
        ));
    }
    Some(quads)
}

#[inline(never)]
pub(super) fn client_rects(node: &LayoutNode<'_>) -> Vec<LayoutRect> {
    if let Some(quads) = svg_client_quads(node) {
        // Element::GetClientRectsNoAdjustment: each quad's bounding box.
        return quads
            .into_iter()
            .map(|quad| {
                let rect = quad.BoundingBox();
                LayoutRect {
                    x: rect.x() as f64,
                    y: rect.y() as f64,
                    width: rect.width() as f64,
                    height: rect.height() as f64,
                }
            })
            .collect();
    }
    let _scope = node.output.engine.NativeScrollPassScope();
    let mut trace = crate::layout_commit::fragment_trace::client_rects();
    let mut rects = Vec::new();
    if node.object.IsLayoutInline() && !node.object.IsSVG() {
        let inline = unsafe { &*DynamicTo::<LayoutInline>(node.object as *const _) };
        // InlineCursor emits several line rects in the same physical
        // container. Map that container once during this query, as the source
        // quad traversal does; no document geometry is cached.
        let mut previous = std::ptr::null();
        let mut transform = None;
        for (container, rect) in inline.ClientRectsInContainers().rects {
            if container != previous {
                previous = container;
                transform = unsafe { container.as_ref() }
                    .and_then(|container| transform_to_root(node.output, container, true));
            }
            if let Some(transform) = &transform {
                rects.push(map_rect(transform, rect));
            }
        }
    } else if let Some(box_) = unsafe { DynamicTo::<LayoutBox>(node.object as *const _).as_ref() } {
        for fragment in box_.PhysicalFragments() {
            if let Some(transform) = transform_to_root(node.output, fragment, false) {
                rects.push(map_rect(
                    &transform,
                    PhysicalRect::new(PhysicalOffset::default(), fragment.Size()),
                ));
            }
        }
    } else if node.object.IsBR() {
        // Element::ClientQuads (element.cc:3366-3369 at 6c1d401f): a <br>'s
        // LayoutBR answers its AbsoluteQuads like a box model object, and
        // GetClientRectsNoAdjustment takes each quad's bounding box.
        let mut quads = Vec::new();
        node.object.AbsoluteQuads(
            &mut quads,
            crate::internal::map_coordinates_flags::MapCoordinatesFlags::default(),
            crate::internal::layout_object::BoxQuadType::kBorder,
        );
        rects.extend(quads.into_iter().map(|quad| {
            let rect = quad.BoundingBox();
            LayoutRect {
                x: rect.x() as f64,
                y: rect.y() as f64,
                width: rect.width() as f64,
                height: rect.height() as f64,
            }
        }));
    }
    trace.set("rects", rects.len() as f64);
    rects
}

#[inline(never)]
pub(super) fn map_rect(transform: &gfx::Transform, rect: PhysicalRect) -> LayoutRect {
    let mapped = transform.MapRect(gfx::RectF::from(rect));
    LayoutRect {
        x: mapped.x() as f64,
        y: mapped.y() as f64,
        width: mapped.width() as f64,
        height: mapped.height() as f64,
    }
}
