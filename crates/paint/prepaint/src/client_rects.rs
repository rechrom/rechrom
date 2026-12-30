//! DOM box geometry does not need clips, display items, outlines or effects.
//! Keep physical coordinate mapping separate from logical paint traversal order.
#![allow(non_snake_case)]
use foundation::StableSort;
use crate::pre_paint_tree_walk::{
    CanPropagateSubpixelAccumulation, NeedsIsolationNodes, NeedsPaintOffsetTranslation,
    SnapToPixel, SourceStyle, SvgViewBoxTransform, TextCombineTransform,
    TransformOriginForStyle, TransformPayloadForRole, TransformPropertyRoles,
    TransformReferenceBoxForStyle,
};
use layout::result::FragmentKind;
use layout::object::LayoutObject;
use layout::result::FragmentPaintData;
use layout::values::NodeKind;
use paint_input_types::layout_input::{Offset, TransformMatrix};
use layout::result::PaintFragmentCursor;
use paint_artifact::geometry_mapper::{
    MapRectToRoot, MultiplyTransforms, ResolveLocalTransformAroundReferenceBox,
    ResolveTransformReferenceRect, TranslationTransform,
};
use paint_artifact::PaintRect;
use std::collections::HashMap;
use style_values::EPosition;

// The flat coordinate mapping of DOM box geometry: each fragment's absolute
// offset in an accumulated paint space and the flat list of the transform
// matrices above it, projected into the property space where a translation
// relates them. Not Chromium (whose client rects map LayoutObject quads
// through LayoutObject::MapLocalToAncestor); PrePaint's builder accumulates
// the LOCAL paint offset instead (pre_paint_tree_walk::
// ResolveFragmentGeometry). Only the DOM geometry query below uses this
// mapping (follow-up: Layout MapLocalToAncestor).

/// One fragment's flat coordinate mapping (ResolveFlatFragmentGeometry).
#[derive(Clone, Copy)]
struct FlatFragmentGeometry {
    pub absolute_offset: Offset,
    pub paint_offset: Offset,
    pub paint_space_origin: Offset,
    pub resets_paint_space: bool,
}

/// The flat form of pre_paint_tree_walk::ResolveFragmentGeometry: the paint
/// offset relative to the accumulated `paint_space_origin`, the object's own
/// flat matrices appended to `transforms`. `property_space_delta` carries the
/// flat space into the property parent's space (local = flat + delta), so
/// the PaintOffsetTranslation rounds the local offset.
fn ResolveFlatFragmentGeometry(
    fragment: &FragmentPaintData,
    // The fragment's offset in its paint-tree parent
    // (PaintFragmentCursor::ViewOffsetInContainer).
    link_offset: Offset,
    parent_offset: Offset,
    mut paint_space_origin: Offset,
    transforms: &mut Vec<TransformMatrix>,
    mut property_space_delta: Offset,
) -> FlatFragmentGeometry {
    let absolute_offset = Offset {
        x: parent_offset.x + link_offset.x,
        y: parent_offset.y + link_offset.y,
    };
    let mut geometry = FlatFragmentGeometry {
        absolute_offset,
        paint_offset: Offset {
            x: absolute_offset.x - paint_space_origin.x,
            y: absolute_offset.y - paint_space_origin.y,
        },
        paint_space_origin,
        resets_paint_space: false,
    };
    let style = SourceStyle(fragment);
    let establishes = fragment.ViewEstablishesPaintState();
    let position = match fragment.GetLayoutObject() {
        Some(object) if fragment.paint.HasSource() => object.StyleRef().GetPosition(),
        _ => EPosition::kStatic,
    };
    let source_object = fragment.GetLayoutObject();
    let sticky_offset = if position == EPosition::kSticky {
        source_object.map_or(Offset::default(), LayoutObject::StickyPaintOffset)
    } else {
        Offset::default()
    };
    let has_sticky_translation = position == EPosition::kSticky
        && (source_object.is_some_and(LayoutObject::HasStickyPaintConstraint)
            || sticky_offset.x != 0.0
            || sticky_offset.y != 0.0);
    let has_paint_offset_translation = NeedsPaintOffsetTranslation(fragment, style);
    let text_combine = source_object.and_then(LayoutObject::PaintTextCombine);
    if establishes
        && (has_paint_offset_translation
            || text_combine.is_some()
            || style.is_some_and(|style| {
                has_sticky_translation
                    || source_object
                        .and_then(LayoutObject::PaintSvgLocalTransform)
                        .is_some()
                    || !TransformPropertyRoles(fragment, style).is_empty()
                    || source_object
                        .and_then(LayoutObject::PaintSvgShape)
                        .is_some_and(|shape| shape.local_transform.is_some())
            }))
    {
        if has_paint_offset_translation {
            let translation_offset = Offset {
                x: SnapToPixel(geometry.paint_offset.x + property_space_delta.x, 1.0)
                    - property_space_delta.x,
                y: SnapToPixel(geometry.paint_offset.y + property_space_delta.y, 1.0)
                    - property_space_delta.y,
            };
            transforms.push(TranslationTransform(translation_offset.x, translation_offset.y));
            paint_space_origin.x += translation_offset.x;
            paint_space_origin.y += translation_offset.y;
            geometry.paint_offset.x -= translation_offset.x;
            geometry.paint_offset.y -= translation_offset.y;
            if NeedsIsolationNodes(fragment) {
                geometry.paint_offset = Offset::default();
            } else if let Some(style) = style {
                let can_propagate = CanPropagateSubpixelAccumulation(fragment, style);
                if !can_propagate.0 {
                    geometry.paint_offset.x = 0.0;
                }
                if !can_propagate.1 {
                    geometry.paint_offset.y = 0.0;
                }
            }
            property_space_delta = Offset::default();
            geometry.resets_paint_space = true;
        }
        if has_sticky_translation {
            let total = Offset {
                x: geometry.paint_offset.x + sticky_offset.x,
                y: geometry.paint_offset.y + sticky_offset.y,
            };
            let rounded = Offset {
                x: SnapToPixel(total.x, 1.0),
                y: SnapToPixel(total.y, 1.0),
            };
            transforms.push(TranslationTransform(rounded.x, rounded.y));
            geometry.paint_offset = Offset {
                x: total.x - rounded.x,
                y: total.y - rounded.y,
            };
        }
        let svg_local_transform = source_object.and_then(LayoutObject::PaintSvgLocalTransform);
        if let Some(style) = style.filter(|_| svg_local_transform.is_none()) {
            let reference_rect = ResolveTransformReferenceRect(
                TransformReferenceBoxForStyle(style),
                fragment.ViewSize(),
                fragment.Borders(),
                fragment.Padding(),
            );
            let transform_origin = TransformOriginForStyle(style);
            for role in TransformPropertyRoles(fragment, style) {
                let payload = TransformPayloadForRole(fragment, style, role);
                let resolved =
                    payload
                        .as_ref()
                        .map_or_else(TransformMatrix::default, |transform| {
                            ResolveLocalTransformAroundReferenceBox(
                                transform,
                                Offset {
                                    x: geometry.paint_offset.x + property_space_delta.x,
                                    y: geometry.paint_offset.y + property_space_delta.y,
                                },
                                reference_rect,
                                transform_origin.as_ref(),
                            )
                        });
                transforms.push(MultiplyTransforms(
                    &TranslationTransform(-property_space_delta.x, -property_space_delta.y),
                    &resolved,
                ));
            }
        }
        if let Some(transform) = svg_local_transform {
            transforms.push(transform);
            paint_space_origin = geometry.absolute_offset;
            geometry.paint_offset = Offset::default();
            geometry.resets_paint_space = true;
        }
        if let Some(local_transform) = source_object
            .and_then(LayoutObject::PaintSvgShape)
            .and_then(|shape| shape.local_transform)
        {
            transforms.push(local_transform);
        }
        if let Some(text_combine) = &text_combine {
            transforms.push(TextCombineTransform(text_combine, geometry.paint_offset));
        }
    }
    geometry.paint_space_origin = paint_space_origin;
    geometry
}

/// The flat origin a DOM geometry walk hands the children: the absolute
/// offset less the live scroll offset.
fn FlatChildGeometryOrigin(fragment: &FragmentPaintData, absolute_offset: Offset) -> Offset {
    if !fragment.ViewEstablishesPaintState() {
        return absolute_offset;
    }
    // PaintLayerScrollableArea's scroll offset of the live source object.
    let scroll_offset = fragment
        .GetLayoutObject()
        .map_or(Offset::default(), LayoutObject::PaintScrollOffset);
    if scroll_offset.x != 0.0 || scroll_offset.y != 0.0 {
        Offset {
            x: absolute_offset.x - scroll_offset.x,
            y: absolute_offset.y - scroll_offset.y,
        }
    } else {
        absolute_offset
    }
}

/// The flat parent origin of `child`: SVG shapes, groups and nested
/// viewports start at the paint space origin (their flat paint offset is
/// zero), everything else at `child_origin`.
fn ResolveFlatChildGeometryOrigin(
    child: &FragmentPaintData,
    // The child's offset in this parent (PaintFragmentCursor::ViewOffsetInContainer).
    child_link_offset: Offset,
    child_origin: Offset,
    paint_space_origin: Offset,
) -> Offset {
    if child.paint.HasSource()
        && matches!(
            child.paint.SourceKind(),
            NodeKind::kSvgShape
                | NodeKind::kSvgImage
                | NodeKind::kSvgGroup
                | NodeKind::kSvgViewportContainer
        )
    {
        Offset {
            x: paint_space_origin.x - child_link_offset.x,
            y: paint_space_origin.y - child_link_offset.y,
        }
    } else {
        child_origin
    }
}

/// The translation `delta` with `flat_world == property_world * T(delta)`,
/// when the two worlds differ by a 2D translation in the property space.
fn FlatToWorldSpaceOffset(
    flat: &[TransformMatrix],
    property_world: &TransformMatrix,
) -> Option<Offset> {
    let mut flat_world = TransformMatrix::default();
    for matrix in flat {
        flat_world = MultiplyTransforms(&flat_world, matrix);
    }
    let f = &flat_world.values;
    let p = &property_world.values;
    if !f.iter().chain(p.iter()).all(|value| value.is_finite())
        || (0..16).any(|index| index != 12 && index != 13 && f[index] != p[index])
        || [2, 3, 6, 7, 8, 9, 11, 14]
            .iter()
            .any(|&index| p[index] != 0.0)
        || p[10] != 1.0
        || p[15] != 1.0
    {
        return None;
    }
    let determinant = p[0] * p[5] - p[4] * p[1];
    if !determinant.is_finite() || determinant.abs() < 1e-12 {
        return None;
    }
    let dx = f[12] - p[12];
    let dy = f[13] - p[13];
    let offset = Offset {
        x: (p[5] * dx - p[4] * dy) / determinant,
        y: (p[0] * dy - p[1] * dx) / determinant,
    };
    (offset.x.is_finite() && offset.y.is_finite()).then_some(offset)
}

const NONE: usize = usize::MAX;
// One contiguous index, with no Box or child/transform vector per fragment.
// The links exist only to retain the established logical fragment rect order.
struct GeometryNode<'a> {
    fragment: GeometryFragmentSource<'a>,
    absolute_offset: Offset,
    rect: Option<PaintRect>,
    parent: usize,
    first_child: usize,
    last_child: usize,
    next_sibling: usize,
    physical_subtree_end: usize,
    /// The fragmentainer this node is inside (0 outside any), carried by the
    /// walk as PrePaintTreeWalk carries `fragmentainer_idx`.
    fragmentainer: u64,
}

#[derive(Clone, Copy)]
struct GeometryFragmentSource<'a>(PaintFragmentCursor<'a>);

impl<'a> GeometryFragmentSource<'a> {
    fn Children(self) -> Vec<Self> {
        self.0.Children().into_iter().map(Self).collect()
    }
}

impl std::ops::Deref for GeometryFragmentSource<'_> {
    type Target = FragmentPaintData;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

// CSSOM line boxes are not paint children. Keep their source enumeration
// order while using the physical container's established coordinate mapping.
struct InlineRectMapper<'a> {
    by_container: HashMap<
        u64,
        Vec<(
            u64,
            usize,
            &'a paint_input_types::FragmentPaintRect,
        )>,
    >,
    rects: HashMap<u64, Vec<Option<PaintRect>>>,
}
fn Gather<'a>(
    fragment: GeometryFragmentSource<'a>,
    parent_offset: Offset,
    paint_space_origin: Offset,
    transforms: &mut Vec<TransformMatrix>,
    property_world: TransformMatrix,
    parent: usize,
    fragmentainer: u64,
    nodes: &mut Vec<GeometryNode<'a>>,
    inline: &mut InlineRectMapper<'a>,
) -> usize {
    // A column or page area opens its own fragmentainer; descendants inherit.
    let fragmentainer = fragment
        .ViewOwnFragmentainerInstanceId()
        .unwrap_or(fragmentainer);
    let inherited = transforms.len();
    let delta = FlatToWorldSpaceOffset(transforms, &property_world).unwrap_or_default();
    let geometry = ResolveFlatFragmentGeometry(
        &fragment,
        fragment.0.ViewOffsetInContainer(),
        parent_offset,
        paint_space_origin,
        transforms,
        delta,
    );
    // The lightweight geometry walk keeps the same real scroll coordinate
    // spaces as PrePaint without constructing clips, effects or property nodes.
    let mut child_property_world = if geometry.resets_paint_space {
        let mut world = TransformMatrix::default();
        for matrix in transforms.iter() {
            world = MultiplyTransforms(&world, matrix);
        }
        world
    } else {
        let mut world = property_world;
        for matrix in &transforms[inherited..] {
            world = MultiplyTransforms(&world, matrix);
        }
        world
    };
    if fragment.ViewEstablishesPaintState() {
        // The live source object's scroll offset (ScrollTranslation).
        let scroll_offset = fragment
            .GetLayoutObject()
            .map_or(Offset::default(), LayoutObject::PaintScrollOffset);
        child_property_world = MultiplyTransforms(
            &child_property_world,
            &TranslationTransform(-scroll_offset.x, -scroll_offset.y),
        );
    }
    let index = nodes.len();
    nodes.push(GeometryNode {
        fragment,
        absolute_offset: geometry.absolute_offset,
        // LayoutSVGHiddenContainer overrides QuadsInAncestorInternal with
        // no quads. Its descendants still expose their own SVG geometry.
        rect: (fragment.ViewKind() == FragmentKind::kBox && !fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer))
            .then(|| {
                MapRectToRoot(
                    PaintRect {
                        x: geometry.paint_offset.x,
                        y: geometry.paint_offset.y,
                        width: fragment.ViewSize().width,
                        height: fragment.ViewSize().height,
                    },
                    transforms,
                )
            })
            .flatten(),
        parent,
        first_child: NONE,
        last_child: NONE,
        next_sibling: NONE,
        physical_subtree_end: 0,
        fragmentainer,
    });
    let child_origin = FlatChildGeometryOrigin(&fragment, geometry.absolute_offset);
    let svg_view_box = SvgViewBoxTransform(&fragment);
    let local = transforms.len();
    if let Some(matrix) = svg_view_box {
        transforms.push(matrix);
        child_property_world = MultiplyTransforms(&child_property_world, &matrix);
    }
    let container_rects = if inline.by_container.is_empty() {
        None
    } else {
        inline.by_container.get(&fragment.ViewFragmentInstanceId())
    };
    if let Some(rects) = container_rects {
        for &(id, index, rect) in rects {
            inline.rects.get_mut(&id).unwrap()[index] = MapRectToRoot(
                PaintRect {
                    x: child_origin.x + rect.offset.x - geometry.paint_space_origin.x,
                    y: child_origin.y + rect.offset.y - geometry.paint_space_origin.y,
                    width: rect.size.width,
                    height: rect.size.height,
                },
                transforms,
            );
        }
    }
    for child in fragment.Children() {
        let child_index = if crate::compositing_reason_finder::IsFixedToView(&child) {
            // Match PrePaint's LayoutView fixed-position context. Client rects
            // are viewport-relative and therefore must not inherit document
            // scroll geometry either.
            Gather(
                child,
                Offset::default(),
                Offset::default(),
                &mut Vec::new(),
                TransformMatrix::default(),
                index,
                fragmentainer,
                nodes,
                inline,
            )
        } else {
            let origin =
                ResolveFlatChildGeometryOrigin(
                    &child,
                    child.0.ViewOffsetInContainer(),
                    child_origin,
                    geometry.paint_space_origin,
                );
            Gather(
                child,
                origin,
                geometry.paint_space_origin,
                transforms,
                child_property_world,
                index,
                fragmentainer,
                nodes,
                inline,
            )
        };
        AppendChild(nodes, index, child_index);
    }
    transforms.truncate(local);
    nodes[index].physical_subtree_end = nodes.len();
    transforms.truncate(inherited);
    index
}

fn AppendChild(nodes: &mut [GeometryNode<'_>], parent: usize, child: usize) {
    let previous = nodes[parent].last_child;
    if previous == NONE {
        nodes[parent].first_child = child;
    } else {
        nodes[previous].next_sibling = child;
    }
    nodes[parent].last_child = child;
    nodes[child].parent = parent;
    nodes[child].next_sibling = NONE;
}

fn FirstLogicalTreeOrder(nodes: &[GeometryNode<'_>], index: usize) -> u64 {
    let order = nodes[index].fragment.paint.LogicalTreeOrder();
    if order != 0 {
        return order;
    }
    let mut first = u64::MAX;
    let mut child = nodes[index].first_child;
    while child != NONE {
        let order = FirstLogicalTreeOrder(nodes, child);
        if order != 0 {
            first = first.min(order);
        }
        child = nodes[child].next_sibling;
    }
    if first == u64::MAX {
        0
    } else {
        first
    }
}

fn DistanceSquared(nodes: &[GeometryNode<'_>], candidate: usize, child: usize) -> f64 {
    let left = nodes[candidate].absolute_offset.x;
    let top = nodes[candidate].absolute_offset.y;
    let right = left + nodes[candidate].fragment.ViewSize().width;
    let bottom = top + nodes[candidate].fragment.ViewSize().height;
    let x = nodes[child].absolute_offset.x;
    let y = nodes[child].absolute_offset.y;
    let dx = if x < left {
        left - x
    } else if x > right {
        x - right
    } else {
        0.0
    };
    let dy = if y < top {
        top - y
    } else if y > bottom {
        y - bottom
    } else {
        0.0
    };
    dx * dx + dy * dy
}

fn LogicalParentOccurrence(
    nodes: &[GeometryNode<'_>],
    child: usize,
    candidates: &[usize],
) -> Option<usize> {
    let fragmentainer = nodes[child].fragmentainer;
    let same_fragmentainer = candidates
        .iter()
        .any(|&index| nodes[index].fragmentainer == fragmentainer);
    let mut smallest = None;
    for &candidate in candidates {
        if same_fragmentainer
            && nodes[candidate].fragmentainer != fragmentainer
        {
            continue;
        }
        smallest = Some(match smallest {
            None => candidate,
            Some(previous) => {
                let distance = DistanceSquared(nodes, candidate, child);
                let previous_distance = DistanceSquared(nodes, previous, child);
                let precedes = if distance != previous_distance {
                    distance < previous_distance
                } else {
                    // Equal distance: the earlier occurrence in the physical
                    // walk (preorder index, i.e. fragment tree order) wins.
                    candidate < previous
                };
                if precedes {
                    candidate
                } else {
                    previous
                }
            }
        });
    }
    smallest
}

/// The occurrence of `index`'s logical parent LayoutObject: the nearest
/// physical ancestor occurrence of that object which establishes paint state,
/// else its only occurrence (preferring the same fragmentainer). Chromium's
/// PrePaintTreeWalk reaches the same containing LayoutObject through its
/// context stack; Rechrom walks physical fragments, so it resolves it here.
fn ResolveLogicalParentOccurrence(
    nodes: &[GeometryNode<'_>],
    index: usize,
    source_nodes: &HashMap<u64, Vec<usize>>,
) -> Option<usize> {
    let parent_node_id = nodes[index].fragment.paint.LogicalParentNodeId()?;
    let mut ancestor = nodes[index].parent;
    while ancestor != NONE && ancestor < nodes.len() {
        let fragment = nodes[ancestor].fragment;
        if fragment.ViewNodeId() == parent_node_id && fragment.ViewEstablishesPaintState() {
            return Some(ancestor);
        }
        if ancestor == 0 {
            break;
        }
        ancestor = nodes[ancestor].parent;
    }
    let candidates = source_nodes.get(&parent_node_id)?;
    let unique = |same_fragmentainer: bool| {
        let mut matches = candidates.iter().copied().filter(|&candidate| {
            candidate != index
                && (!same_fragmentainer
                    || nodes[candidate].fragmentainer
                        == nodes[index].fragmentainer)
        });
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    };
    unique(true).or_else(|| unique(false))
}

fn RestoreLogicalOutOfFlowParents(nodes: &mut [GeometryNode<'_>]) {
    let mut source_nodes: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut instances = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let fragment = node.fragment;
        let instance = fragment.ViewFragmentInstanceId();
        if instance != 0 {
            assert!(
                instances
                    .insert(instance, index)
                    .is_none(),
                "FragmentTree contains duplicate fragment_instance_id values"
            );
        }
        if fragment.ViewNodeId() != 0
            && fragment.paint.HasSource()
            && fragment.ViewEstablishesPaintState()
        {
            source_nodes
                .entry(fragment.ViewNodeId())
                .or_default()
                .push(index);
        }
    }
    // Resolve every occurrence against the physical tree before any node is
    // moved: the containing LayoutObject's occurrence on the physical
    // ancestor chain, else its only occurrence (stage 5 of the export removal;
    // the Layout export no longer resolves these per publication).
    let resolved: Vec<Option<usize>> = (0..nodes.len())
        .map(|index| ResolveLogicalParentOccurrence(nodes, index, &source_nodes))
        .collect();
    let mut detached = Vec::new();
    let mut index = 1;
    while index < nodes.len() {
        let fragment = nodes[index].fragment;
        let logical_id = fragment.paint.LogicalParentNodeId();
        let logical_parent = resolved[index].or_else(|| {
            logical_id
                .and_then(|id| source_nodes.get(&id))
                .and_then(|candidates| LogicalParentOccurrence(nodes, index, candidates))
        });
        let is_out_of_flow = fragment
            .GetLayoutObject()
            .is_some_and(|object| object.StyleRef().HasOutOfFlowPosition());
        if let Some(logical) = logical_parent.filter(|&logical| {
            is_out_of_flow
                && logical_id.is_some()
                && logical != index
                && !(logical < index && index < nodes[logical].physical_subtree_end)
        }) {
            let parent = nodes[index].parent;
            let mut previous = NONE;
            let mut child = nodes[parent].first_child;
            while child != index {
                previous = child;
                child = nodes[child].next_sibling;
            }
            let next = nodes[index].next_sibling;
            if previous == NONE {
                nodes[parent].first_child = next;
            } else {
                nodes[previous].next_sibling = next;
            }
            if nodes[parent].last_child == index {
                nodes[parent].last_child = previous;
            }
            nodes[index].next_sibling = NONE;
            detached.push((logical, index));
            // The paint walk also leaves the detached subtree's own physical
            // geometry and parenting intact at this point.
            index = nodes[index].physical_subtree_end;
        } else {
            index += 1;
        }
    }
    for (parent, child) in detached {
        let order = FirstLogicalTreeOrder(nodes, child);
        let mut previous = NONE;
        let mut sibling = nodes[parent].first_child;
        while sibling != NONE {
            let sibling_order = FirstLogicalTreeOrder(nodes, sibling);
            if order != 0 && sibling_order != 0 && sibling_order > order {
                break;
            }
            previous = sibling;
            sibling = nodes[sibling].next_sibling;
        }
        nodes[child].parent = parent;
        nodes[child].next_sibling = sibling;
        if previous == NONE {
            nodes[parent].first_child = child;
        } else {
            nodes[previous].next_sibling = child;
        }
        if sibling == NONE {
            nodes[parent].last_child = child;
        }
    }
}

fn PrepareOrder(
    nodes: &[GeometryNode<'_>],
    index: usize,
    orders: &mut [u64],
    postorder: &mut Vec<usize>,
) -> u64 {
    let mut first = u64::MAX;
    let mut child = nodes[index].first_child;
    while child != NONE {
        let order = PrepareOrder(nodes, child, orders, postorder);
        if order != 0 {
            first = first.min(order);
        }
        child = nodes[child].next_sibling;
    }
    let own = nodes[index].fragment.paint.LogicalTreeOrder();
    orders[index] = if own != 0 {
        own
    } else if first != u64::MAX {
        first
    } else {
        0
    };
    postorder.push(index);
    orders[index]
}

fn RestoreLogicalSiblingOrder(nodes: &mut [GeometryNode<'_>]) {
    if !nodes
        .iter()
        .any(|node| node.fragment.paint.LogicalTreeOrder() != 0)
    {
        return;
    }
    let mut orders = vec![0; nodes.len()];
    let mut postorder = Vec::with_capacity(nodes.len());
    PrepareOrder(nodes, 0, &mut orders, &mut postorder);
    let mut siblings = Vec::new();
    let mut ordered = Vec::new();
    for index in postorder {
        siblings.clear();
        ordered.clear();
        let mut child = nodes[index].first_child;
        while child != NONE {
            siblings.push(child);
            if orders[child] != 0 {
                ordered.push(child);
            }
            child = nodes[child].next_sibling;
        }
        // Preserve anonymous zero-order slots, as the paint tree does.
        ordered.stable_sort_by_key(|&child| orders[child]);
        let mut ordered = ordered.iter();
        for child in &mut siblings {
            if orders[*child] != 0 {
                *child = *ordered.next().unwrap();
            }
        }
        nodes[index].first_child = siblings.first().copied().unwrap_or(NONE);
        nodes[index].last_child = siblings.last().copied().unwrap_or(NONE);
        for (slot, &child) in siblings.iter().enumerate() {
            nodes[child].next_sibling = siblings.get(slot + 1).copied().unwrap_or(NONE);
        }
    }
}

fn Collect(nodes: &[GeometryNode<'_>], index: usize, output: &mut HashMap<u64, Vec<PaintRect>>) {
    if let Some(rect) = nodes[index].rect {
        output
            .entry(nodes[index].fragment.ViewNodeId())
            .or_default()
            .push(rect);
    }
    let mut child = nodes[index].first_child;
    while child != NONE {
        Collect(nodes, child, output);
        child = nodes[child].next_sibling;
    }
}

pub fn CollectFragmentClientRects(root: PaintFragmentCursor<'_>) -> HashMap<u64, Vec<PaintRect>> {
    CollectFragmentClientRectsFromSource(GeometryFragmentSource(root))
}

fn CollectFragmentClientRectsFromSource(
    root: GeometryFragmentSource<'_>,
) -> HashMap<u64, Vec<PaintRect>> {
    let mut nodes = Vec::new();
    let mut inline = InlineRectMapper {
        by_container: HashMap::new(),
        rects: HashMap::new(),
    };
    Gather(
        root,
        Offset::default(),
        Offset::default(),
        &mut Vec::new(),
        TransformMatrix::default(),
        NONE,
        0,
        &mut nodes,
        &mut inline,
    );
    if nodes
        .iter()
        .any(|node| node.fragment.paint.LogicalParentNodeId().is_some())
    {
        RestoreLogicalOutOfFlowParents(&mut nodes);
    }
    RestoreLogicalSiblingOrder(&mut nodes);
    let mut output = HashMap::new();
    Collect(&nodes, 0, &mut output);
    for (id, rects) in inline.rects {
        output.insert(id, rects.into_iter().flatten().collect());
    }
    // cpp: document.cc:AdjustRectForScrollAndAbsoluteZoom;
    // cpp: layout/adjust_for_absolute_zoom.h. Client quads are collected in
    // LayoutZoomFactor coordinates, then exposed to script in CSS pixels. CSS
    // `zoom` remains represented by the geometry itself; only the frame-level
    // absolute layout zoom is removed here.
    let layout_zoom = root
        .0
        .DocumentResources()
        .map_or(1.0, |resources| resources.layout_zoom_factor)
        .max(f64::MIN_POSITIVE);
    if layout_zoom != 1.0 {
        for rects in output.values_mut() {
            for rect in rects {
                rect.x /= layout_zoom;
                rect.y /= layout_zoom;
                rect.width /= layout_zoom;
                rect.height /= layout_zoom;
            }
        }
    }
    output
}
