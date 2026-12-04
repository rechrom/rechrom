//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/layout/svg/svg_resources.cc:60-113. Queries borrow resident native
//! Layout owners; effect geometry is never reconstructed from a Paint graph.
#![allow(non_snake_case)]
use crate::layout_svg_shape::LayoutSVGShape;
use foundation::gfx;
use layout_base::internal::layout_object::LayoutObject;
use layout_style::style::computed_style_constants::GeometryBox;

pub fn ObjectBoundingBox(object: &LayoutObject) -> gfx::RectF {
    if object.IsSVGShape() {
        return unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }
            .ObjectBoundingBox();
    }
    if object.IsSVGText() || object.IsSVGInline() {
        return crate::svg_text_visual_rect::ObjectBoundingBox(object);
    }
    if object.IsSVGForeignObject() {
        return ForeignObjectViewport(object);
    }
    ContainerObjectBounds(object).bounds
}
// Source SVGContentContainer::UpdateBoundingBoxes (cc:200-223). Keep the
// decorated geometry on its native owner, beside the retained object bounds.
pub fn DecoratedBoundingBox(object: &LayoutObject) -> gfx::RectF {
    if object.IsSVGShape() {
        return unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }
            .DecoratedBoundingBox();
    }
    if object.IsSVGText() || object.IsSVGInline() {
        return crate::svg_text_visual_rect::VisualRectInLocalSVGCoordinates(object);
    }
    if object.IsSVGForeignObject() {
        return unsafe {
            &*(object as *const LayoutObject)
                .cast::<crate::layout_svg_foreign_object::LayoutSVGForeignObject>()
        }
        .DecoratedBoundingBox();
    }
    ContainerObjectBounds(object).decorated
}
pub fn StrokeBoundingBox(object: &LayoutObject) -> gfx::RectF {
    if object.IsSVGShape() {
        return unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }
            .StrokeBoundingBox();
    }
    if object.IsSVGText() || object.IsSVGInline() {
        return crate::svg_text_visual_rect::StrokeBoundingBox(object);
    }
    if object.IsSVGForeignObject() {
        return ForeignObjectViewport(object);
    }
    ContainerStrokeBoundingBox(object)
}
#[derive(Clone, Copy, Default)]
pub(crate) struct SvgObjectBounds {
    pub bounds: gfx::RectF,
    pub valid: bool,
    pub decorated: gfx::RectF,
}
fn ContainerObjectBounds(object: &LayoutObject) -> SvgObjectBounds {
    if object.IsSVGRoot() {
        return unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_root::LayoutSVGRoot>()
        }
        .ObjectBounds();
    }
    assert!(
        object.IsSVGContainer(),
        "SVG bounds require a native geometry owner"
    );
    unsafe { &*(object as *const LayoutObject).cast::<crate::layout_svg_group::LayoutSVGGroup>() }
        .ObjectBounds()
}
fn HasValidBoundingBoxForContainer(object: &LayoutObject) -> bool {
    if object.IsSVGShape() {
        return !unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }
            .IsShapeEmpty();
    }
    if object.IsSVGText() {
        return unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_text::LayoutSVGText>()
        }
        .IsObjectBoundingBoxValid();
    }
    if object.IsSVGForeignObject() {
        return !ObjectBoundingBox(object).IsEmpty();
    }
    object.IsSVGContainer() && !object.IsSVGHiddenContainer() && ContainerObjectBounds(object).valid
}
// core/layout/svg/svg_content_container.cc:200-225. This runs once after
// child layout and retains the native content owner's bounds and validity.
pub(crate) fn CollectObjectBounds(object: &LayoutObject) -> SvgObjectBounds {
    let mut result = SvgObjectBounds::default();
    let mut child = object.SlowFirstChild();
    while let Some(child_object) = unsafe { child.as_ref() } {
        if HasValidBoundingBoxForContainer(child_object) {
            result.decorated.Union(
                child_object
                    .LocalToSVGParentTransform()
                    .MapRect(DecoratedBoundingBox(child_object)),
            );
            let mut bounds = ObjectBoundingBox(child_object);
            if child_object.IsSVGForeignObject() {
                let zoom = child_object.StyleRef().EffectiveZoom();
                bounds = gfx::RectF::new(
                    gfx::PointF::new(bounds.x() * zoom, bounds.y() * zoom),
                    gfx::SizeF::new(bounds.width() * zoom, bounds.height() * zoom),
                );
            }
            let rect = child_object.LocalToSVGParentTransform().MapRect(bounds);
            if !result.valid {
                result.bounds = rect;
                result.valid = true;
            } else {
                // gfx::RectF::UnionEvenIfEmpty preserves degenerate line boxes.
                let left = result.bounds.x().min(rect.x());
                let top = result.bounds.y().min(rect.y());
                let right = result.bounds.right().max(rect.right());
                let bottom = result.bounds.bottom().max(rect.bottom());
                result.bounds = gfx::RectF::new(
                    gfx::PointF::new(left, top),
                    gfx::SizeF::new(right - left, bottom - top),
                );
            }
        }
        child = child_object.NextSibling();
    }
    result
}
// core/layout/svg/svg_content_container.cc:254-265 computes stroke bounds on
// demand from child native geometry, unlike the retained object bounding box.
fn ContainerStrokeBoundingBox(object: &LayoutObject) -> gfx::RectF {
    let mut bounds = gfx::RectF::default();
    let mut child = object.SlowFirstChild();
    while let Some(child_object) = unsafe { child.as_ref() } {
        if HasValidBoundingBoxForContainer(child_object) {
            bounds.Union(
                child_object
                    .LocalToSVGParentTransform()
                    .MapRect(StrokeBoundingBox(child_object)),
            );
        }
        child = child_object.NextSibling();
    }
    bounds
}
// layout_svg_foreign_object.cc:45-58,114-124. The viewport is in unzoomed
// SVG user space; CSS border-box dimensions are not its reference geometry.
fn ForeignObjectViewport(object: &LayoutObject) -> gfx::RectF {
    unsafe {
        &*(object as *const LayoutObject)
            .cast::<crate::layout_svg_foreign_object::LayoutSVGForeignObject>()
    }
    .ObjectBoundingBox()
}

pub fn ReferenceBoxForEffects(object: &LayoutObject, geometry: GeometryBox) -> gfx::RectF {
    let mut owner = object;
    if owner.IsSVGInline() {
        while !owner.IsSVGText() {
            owner = unsafe { owner.Parent().as_ref() }
                .expect("SVG inline requires its native SVG text ancestor");
        }
    }
    match geometry {
        GeometryBox::kPaddingBox | GeometryBox::kContentBox | GeometryBox::kFillBox => {
            ObjectBoundingBox(owner)
        }
        GeometryBox::kMarginBox | GeometryBox::kBorderBox | GeometryBox::kStrokeBox => {
            StrokeBoundingBox(owner)
        }
        GeometryBox::kViewBox => gfx::RectF::new(
            gfx::PointF::default(),
            crate::svg_viewport::ResolveViewport(owner),
        ),
        _ => panic!("unreachable SVG effects geometry box"),
    }
}

// SVGResource::ClientEntry / ResourceContainer / FindCycle,
// core/svg/svg_resource.cc:138-194. The existing resource snapshot supplies
// target identity and the invalidation version; its Paint graphs are unused.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CycleCheck {
    NeedCheck,
    PerformingCheck,
    HasCycle,
    NoCycle,
}
use crate::layout_svg_resource_container::{ResourceClientKind, SVGResourceClientKey};
#[derive(Default)]
pub(crate) struct ResourceCycleCache {
    version: Option<layout_base::internal::paint_input::SvgClipResourceVersion>,
    clients: std::collections::HashMap<SVGResourceClientKey, CycleCheck>,
}
impl ResourceCycleCache {
    /// SVGResource::AddClient: `entry.cached_cycle_check = kNeedCheck`.
    pub(crate) fn ResetClient(&mut self, client: SVGResourceClientKey) {
        self.clients.insert(client, CycleCheck::NeedCheck);
    }
    /// SVGResource::RemoveClient erased the client's entry.
    pub(crate) fn ForgetClient(&mut self, client: SVGResourceClientKey) {
        self.clients.remove(&client);
    }
    /// SVGResource::InvalidateCycleCache (svg_resource.cc:112-115).
    pub(crate) fn ResetAll(&mut self) {
        for state in self.clients.values_mut() {
            *state = CycleCheck::NeedCheck;
        }
    }
    fn InvalidateFor(
        &mut self,
        version: layout_base::internal::paint_input::SvgClipResourceVersion,
    ) {
        if self.version != Some(version) {
            // SVGResource::InvalidateCycleCache cc:112-115. These entries
            // cache query results, not ownership/registration of DOM clients.
            self.clients.clear();
            self.version = Some(version);
        }
    }
}
fn LookupResource<'a>(
    tree: &'a layout_base::internal::layout_object_builder::LayoutObjectTree,
    client: &LayoutObject,
    url: &str,
    scope: Option<layout_style::style::reference_clip_path_operation::SvgClipResourceScope>,
) -> Option<&'a crate::layout_svg_resource_container::LayoutSVGResourceContainer> {
    let binding = &client.AttachedStyleResources()?.svg_clip_resources;
    let scope = scope.unwrap_or(binding.scope);
    if scope.document_id != binding.snapshot.version.document_id {
        return None;
    }
    let Some(fragment) = url.strip_prefix('#') else {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "external SVG resource loading is not translated",
        ));
    };
    if fragment.contains('%') {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "encoded SVG fragment resource identity is not translated",
        ));
    }
    let entry = binding
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.scope_id == scope.tree_scope_id && entry.id == fragment)?;
    tree.GetLayoutObjectForNode(entry.target_node_id)
        .and_then(AsResource)
}
fn LookupClipper<'a>(
    tree: &'a layout_base::internal::layout_object_builder::LayoutObjectTree,
    client: &LayoutObject,
    reference: &layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation,
) -> Option<&'a crate::layout_svg_resource_clipper::LayoutSVGResourceClipper> {
    let resource = LookupResource(
        tree,
        client,
        &reference.Url().Utf8(),
        reference.ResourceScope(),
    )?;
    (resource.RuntimeClass()
        == layout_base::internal::layout_object::LayoutObjectClass::SvgResourceClipper)
        .then(|| unsafe { &*(resource as *const _ as *const LayoutObject).cast() })
}

fn ClientCycleStateWithIdentity(
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
    client: &LayoutObject,
    identity: ResourceClientKind,
) -> CycleCheck {
    let key = ClientKey(client, identity);
    // All clients observe the target's resource generation. Borrowing a
    // client's older style binding here could reset a live DFS mid-check.
    let version = resource
        .AttachedStyleResources()
        .expect("an SVG resource container is attached by the LayoutTreeBuilder")
        .svg_clip_resources
        .snapshot
        .version;
    let mut cache = resource.client_cycle_cache.borrow_mut();
    cache.InvalidateFor(version);
    *cache
        .clients
        .entry(key)
        .or_insert(CycleCheck::NeedCheck)
}
// SVGResourceClient identity: the client element's node (its GetNode()).
fn ClientKey(client: &LayoutObject, kind: ResourceClientKind) -> SVGResourceClientKey {
    SVGResourceClientKey {
        node: client
            .DOMNodeHandle()
            .expect("SVG resource clients are element layout objects"),
        kind,
    }
}
fn SetClientCycleStateWithIdentity(
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
    client: &LayoutObject,
    state: CycleCheck,
    identity: ResourceClientKind,
) {
    let key = ClientKey(client, identity);
    // All clients observe the target's resource generation. Borrowing a
    // client's older style binding here could reset a live DFS mid-check.
    let version = resource
        .AttachedStyleResources()
        .expect("an SVG resource container is attached by the LayoutTreeBuilder")
        .svg_clip_resources
        .snapshot
        .version;
    let mut cache = resource.client_cycle_cache.borrow_mut();
    cache.InvalidateFor(version);
    cache.clients.insert(key, state);
}
fn ReferenceOperation(
    object: &LayoutObject,
) -> Option<&layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation> {
    let operation = unsafe { object.StyleRef().ClipPath()?.as_ref() }?;
    if operation.GetType() != layout_style::style::clip_path_operation::OperationType::kReference
    {
        return None;
    }
    Some(unsafe {
        &*(operation as *const dyn layout_style::style::clip_path_operation::ClipPathOperation as *const layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation)
    })
}
fn AsResource(
    object: &LayoutObject,
) -> Option<&crate::layout_svg_resource_container::LayoutSVGResourceContainer> {
    object
        .IsSVGResourceContainer()
        .then(|| unsafe { &*(object as *const LayoutObject).cast() })
}
fn FindCycleInResources(
    lookup: Lookup<'_>,
    object: &LayoutObject,
) -> bool {
    if !object.IsSVG() || object.IsText() {
        return false;
    }
    if let Some(reference) = ReferenceOperation(object) {
        if let Some(resource) = lookup.Resource(
            object,
            &reference.Url().Utf8(),
            reference.ResourceScope(),
        ) {
            if FindCycleForClient(lookup, resource, object) {
                return true;
            }
        }
    }
    // CollectResources, resource_container.cc:214-238: preserve source order.
    for operation in object.StyleRef().Filter().Operations() {
        let operation = unsafe { &*operation.Get() };
        if operation.GetType() != layout_style::style::filter_operation::OperationType::kReference
        {
            continue;
        }
        let reference = unsafe {
            &*(operation as *const _
                as *const layout_style::style::filter_operation::ReferenceFilterOperation)
        };
        if let Some(resource) = lookup.Resource(object, &reference.Url().Utf8(), None) {
            if FindCycleForClient(lookup, resource, object) {
                return true;
            }
        }
    }
    for marker in if HasMarkerClient(object) {
        [
            object.StyleRef().MarkerStartResource(),
            object.StyleRef().MarkerMidResource(),
            object.StyleRef().MarkerEndResource(),
        ]
    } else {
        [std::ptr::null_mut(); 3]
    } {
        let Some(marker) = (unsafe { marker.as_ref() }) else {
            continue;
        };
        if let Some(resource) = lookup.Resource(object, &marker.Url().Utf8(), None) {
            if FindCycleForClient(lookup, resource, object) {
                return true;
            }
        }
    }
    if object.IsSVGShape() || object.IsSVGText() || object.IsSVGInline() {
        for paint in [
            object.StyleRef().FillPaint(),
            object.StyleRef().StrokePaint(),
        ] {
            if !paint.HasUrl() {
                continue;
            }
            if let Some(resource) = lookup.Resource(object, &paint.GetUrl().Utf8(), None) {
                if FindCycleForClient(lookup, resource, object) {
                    return true;
                }
            }
        }
    }
    // Mask images share this resource's ImageResourceObserver adapter for
    // the same native LayoutObject, independently of its SVG element client.
    let mut layer =
        object.StyleRef().MaskLayers() as *const layout_style::style::fill_layer::FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        layer = current.Next();
        let Some(image) = (unsafe { current.GetImage().as_ref() }) else {
            continue;
        };
        let Some(mask) = layout_style::style::style_mask_source_image::MaskSourceImage(image)
        else {
            continue;
        };
        if !mask.IsLocal() {
            continue;
        }
        if mask.HasEncodedFragment() {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "encoded SVG mask resource identity is not translated",
            ));
        }
        let url = format!("#{}", mask.NormalizedFragment());
        if let Some(resource) = lookup.Resource(object, &url, mask.ResourceScope()) {
            if FindCycleForClientWithIdentity(
                lookup,
                resource,
                object,
                ResourceClientKind::ImageObserver,
            ) {
                return true;
            }
        }
    }
    false
}
fn FindCycleInSubtree(
    lookup: Lookup<'_>,
    root: &LayoutObject,
) -> bool {
    FindCycleInResources(lookup, root) || FindCycleInDescendants(lookup, root)
}
fn FindCycleInDescendants(
    lookup: Lookup<'_>,
    root: &LayoutObject,
) -> bool {
    let mut next = root.SlowFirstChild();
    while let Some(object) = unsafe { next.as_ref() } {
        if object.IsSVGResourceContainer() {
            next = object.NextInPreOrderAfterChildren(root);
            continue;
        }
        if FindCycleInResources(lookup, object) {
            return true;
        }
        next = object.NextInPreOrder(root);
    }
    false
}
fn FindCycleFromSelf(
    lookup: Lookup<'_>,
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
) -> bool {
    use layout_base::internal::layout_object::LayoutObjectClass;
    let root: &LayoutObject = resource;
    if root.RuntimeClass() == LayoutObjectClass::SvgResourceClipper
        && FindCycleInResources(lookup, root)
    {
        return true;
    }
    // layout_svg_resource_marker.cc:58-61.
    if root.RuntimeClass() == LayoutObjectClass::SvgResourceMarker {
        return FindCycleInSubtree(lookup, root);
    }
    // layout_svg_resource_filter.cc:68-82: the direct feImage children's
    // TargetElement of the filter element GetNode().
    if root.RuntimeClass() == LayoutObjectClass::SvgResourceFilter {
        return root.GetNode().is_some_and(|filter| {
            filter
                .SVGFilterImageTargets()
                .into_iter()
                .filter_map(|target| lookup.ObjectForLiveNode(target))
                .any(|target| FindCycleInSubtree(lookup, target))
        });
    }
    if root.RuntimeClass() == LayoutObjectClass::SvgResourcePattern {
        // pattern.cc:115-124 uses the DOM-collected content element,
        // including href inheritance, then traverses its native descendants.
        let target = root
            .GetNode()
            .and_then(|pattern| pattern.SVGPatternContentTarget());
        return target
            .and_then(|id| lookup.ObjectForNodeId(root, id))
            .is_some_and(|content| FindCycleInDescendants(lookup, content));
    }
    FindCycleInDescendants(lookup, root)
}
fn FindCycleForClient(
    lookup: Lookup<'_>,
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
    client: &LayoutObject,
) -> bool {
    FindCycleForClientWithIdentity(lookup, resource, client, ResourceClientKind::Element)
}
fn FindCycleForClientWithIdentity(
    lookup: Lookup<'_>,
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
    client: &LayoutObject,
    identity: ResourceClientKind,
) -> bool {
    match ClientCycleStateWithIdentity(resource, client, identity) {
        CycleCheck::NeedCheck => {
            SetClientCycleStateWithIdentity(
                resource,
                client,
                CycleCheck::PerformingCheck,
                identity,
            );
            let cycle = FindCycleFromSelf(lookup, resource);
            SetClientCycleStateWithIdentity(
                resource,
                client,
                if cycle {
                    CycleCheck::HasCycle
                } else {
                    CycleCheck::NoCycle
                },
                identity,
            );
            false
        }
        CycleCheck::NoCycle => {
            SetClientCycleStateWithIdentity(
                resource,
                client,
                CycleCheck::PerformingCheck,
                identity,
            );
            let cycle = FindCycleFromSelf(lookup, resource);
            SetClientCycleStateWithIdentity(resource, client, CycleCheck::NoCycle, identity);
            cycle
        }
        CycleCheck::PerformingCheck => true,
        CycleCheck::HasCycle => false,
    }
}
fn ResourceHasNoCycle(
    lookup: Lookup<'_>,
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
    client: &LayoutObject,
) -> bool {
    ResourceHasNoCycleWithIdentity(lookup, resource, client, ResourceClientKind::Element)
}
// SVGResource::ResourceContainer's cycle gate (svg_resource.cc:138-157).
// FindCycle runs with no cache borrowed; callers borrow resource caches only
// after this returns.
fn ResourceHasNoCycleWithIdentity(
    lookup: Lookup<'_>,
    resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer,
    client: &LayoutObject,
    identity: ResourceClientKind,
) -> bool {
    if ClientCycleStateWithIdentity(resource, client, identity) == CycleCheck::NeedCheck {
        SetClientCycleStateWithIdentity(resource, client, CycleCheck::PerformingCheck, identity);
        let cycle = FindCycleFromSelf(lookup, resource);
        SetClientCycleStateWithIdentity(
            resource,
            client,
            if cycle {
                CycleCheck::HasCycle
            } else {
                CycleCheck::NoCycle
            },
            identity,
        );
    }
    ClientCycleStateWithIdentity(resource, client, identity) == CycleCheck::NoCycle
}
pub(crate) fn FilterResourceTarget(
    tree: &layout_base::internal::layout_object_builder::LayoutObjectTree,
    client: &LayoutObject,
    reference: &layout_style::style::filter_operation::ReferenceFilterOperation,
) -> Option<u64> {
    let resource = LookupResource(tree, client, &reference.Url().Utf8(), None)?;
    if !ResourceHasNoCycle(Lookup::Snapshot(tree), resource, client)
        || resource.RuntimeClass()
            != layout_base::internal::layout_object::LayoutObjectClass::SvgResourceFilter
    {
        return None;
    }
    resource.GetNode().map(|node| node.Id())
}
// SVGResources::SupportsMarkers (svg_resources.cc): the client element is an
// SVGPathElement, SVGLineElement, SVGPolylineElement or SVGPolygonElement.
fn HasMarkerClient(object: &LayoutObject) -> bool {
    if !object.IsSVGShape() {
        return false;
    }
    object.GetNode().is_some_and(|node| {
        node.IsSVGElement() && matches!(node.LocalName(), "path" | "line" | "polyline" | "polygon")
    })
}
pub(crate) fn ResolveMarker<'a>(
    tree: &'a layout_base::internal::layout_object_builder::LayoutObjectTree,
    client: &LayoutObject,
    reference: *mut layout_style::style::style_svg_resource::StyleSVGResource,
) -> Option<&'a crate::layout_svg_resource_marker::LayoutSVGResourceMarker> {
    let reference = unsafe { reference.as_ref() }?;
    let resource = LookupResource(tree, client, &reference.Url().Utf8(), None)?;
    if !ResourceHasNoCycle(Lookup::Snapshot(tree), resource, client)
        || resource.RuntimeClass()
            != layout_base::internal::layout_object::LayoutObjectClass::SvgResourceMarker
    {
        return None;
    }
    Some(unsafe {
        &*(resource as *const _ as *const LayoutObject)
            .cast::<crate::layout_svg_resource_marker::LayoutSVGResourceMarker>()
    })
}
// SVGContentContainer::LayoutMarkerResourcesIfNeeded, cc:24-34,56-72.
pub(crate) fn LayoutMarkerResourcesIfNeeded(
    object: &LayoutObject,
    info: &layout_base::internal::svg_layout_info::SVGLayoutInfo,
) -> bool {
    if !HasMarkerClient(object) || !object.StyleRef().HasMarkers() {
        return false;
    }
    layout_base::internal::layout_pass_scope::LayoutPassScope::WithSVGResourceTree(|tree| {
        let style = object.StyleRef();
        let mut dependent = false;
        for reference in [
            style.MarkerStartResource(),
            style.MarkerMidResource(),
            style.MarkerEndResource(),
        ] {
            let Some(marker) = ResolveMarker(tree, object, reference) else {
                continue;
            };
            // marker->GetNode()->GetLayoutObject(): the mutable marker object.
            let pointer = marker.GetNode().map_or(
                std::ptr::null_mut(),
                layout_base::internal::layout_object::LayoutObjectFromNode,
            );
            let Some(marker) = (unsafe { pointer.as_mut() }) else {
                continue;
            };
            if info.viewport_changed && marker.HasViewportDependence() {
                marker.SetNeedsLayoutWithMarking(
                    unsafe {
                        &layout_base::internal::layout_invalidation_reason::kSvgChanged
                    },
                    layout_base::internal::layout_object::MarkingBehavior::kMarkOnlyThis,
                );
            }
            if marker.NeedsLayout() {
                let result = marker.UpdateSVGLayout(info);
                marker.SetHasViewportDependence(result.has_viewport_dependence);
            }
            dependent |= marker.HasViewportDependence();
        }
        dependent
    })
    .expect("SVG marker layout borrows the native resource tree scope")
}
pub fn ResolveClipPathTarget<'a>(
    tree: &'a layout_base::internal::layout_object_builder::LayoutObjectTree,
    client: &LayoutObject,
    reference: &layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation,
) -> Option<&'a crate::layout_svg_resource_clipper::LayoutSVGResourceClipper> {
    let clipper = LookupClipper(tree, client, reference)?;
    let resource: &crate::layout_svg_resource_container::LayoutSVGResourceContainer = clipper;
    ResourceHasNoCycle(Lookup::Snapshot(tree), resource, client).then_some(clipper)
}

/// Native SVG client owns the cached FilterEffect bounds data, independently
/// of the thread or Paint projection consuming its exact result.
pub fn ApplyFiltersToRect(
    tree: &layout_base::internal::layout_object_builder::LayoutObjectTree,
    object: &LayoutObject,
    rect: gfx::RectF,
) -> gfx::RectF {
    let cache = if object.IsSVGShape() {
        &unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_shape::LayoutSVGShape>()
        }
        .effect_bounds
    } else if object.IsSVGText() {
        &unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_text::LayoutSVGText>()
        }
        .effect_bounds
    } else if object.IsSVGRoot() {
        &unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_root::LayoutSVGRoot>()
        }
        .effect_bounds
    } else {
        assert!(object.IsSVGContainer() || object.IsSVGForeignObject());
        &unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_group::LayoutSVGGroup>()
        }
        .effect_bounds
    };
    cache.ApplyFiltersToRect(tree, object, rect)
}
pub fn HasPaintServer(
    tree: &layout_base::internal::layout_object_builder::LayoutObjectTree,
    object: &LayoutObject,
    stroke: bool,
) -> bool {
    let paint = if stroke {
        object.StyleRef().StrokePaint()
    } else {
        object.StyleRef().FillPaint()
    };
    if paint.HasColor() {
        return true;
    }
    if !paint.HasUrl() {
        return false;
    }
    let url = paint.GetUrl().Utf8();
    if !url.starts_with('#') || url.contains('%') {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "external or encoded SVG paint-server IRI is not translated",
        ));
    }
    let Some(resource) = LookupResource(tree, object, &url, None) else {
        return false;
    };
    let target: &LayoutObject = resource;
    if !target.RuntimeClass().IsSVGPaintServer() {
        return false;
    }
    ResourceHasNoCycle(Lookup::Snapshot(tree), resource, object)
}
pub fn IsObjectBoundingBoxValid(object: &LayoutObject) -> bool {
    HasValidBoundingBoxForContainer(object)
}

// SVGGraphicsElement.cc:49-70,89-104,233-261. Native validity and ancestor
// ownership are queried here; Browser routes only the source counter outputs.
pub fn ResizeObserverBBoxDiagnostics(object: &LayoutObject) -> (bool, bool) {
    let bbox = ObjectBoundingBox(object);
    if bbox == gfx::RectF::default() {
        return (false, false);
    }
    let valid = if object.IsSVGImage() {
        !bbox.IsEmpty()
    } else {
        HasValidBoundingBoxForContainer(object)
    };
    let mut current = object as *const LayoutObject;
    let mut non_rendered = false;
    while let Some(ancestor) = unsafe { current.as_ref() } {
        if ancestor.IsSVGHiddenContainer() {
            non_rendered = true;
            break;
        }
        if ancestor.IsSVGRoot() {
            break;
        }
        current = ancestor.Parent();
    }
    let nested_empty = object.IsSVGViewportContainer()
        && unsafe {
            &*(object as *const LayoutObject)
                .cast::<crate::layout_svg_viewport_container::LayoutSVGViewportContainer>()
        }
        .Viewport()
        .IsEmpty();
    (!valid || non_rendered, nested_empty)
}

// ---------------------------------------------------------------------------
// Phase LD: live SVGResource lookup and the SVGResources accessors.
//
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15: a style `url(#id)`
// names a LocalSVGResource of the client's TreeScope
// (SVGTreeScopedResources); its Target() is `TreeScope::getElementById(id)`
// and ResourceContainer(client) is that element's LayoutObject when it is a
// LayoutSVGResourceContainer and the client sees no cycle
// (core/svg/svg_resource.cc:125-157,196-228;
// core/layout/svg/layout_svg_resource_container.h:177-198). Here the client's
// live ComputedStyle reference is resolved against the live Document, never
// the document resource snapshot. A target without a LayoutObject is
// unavailable, as in Chromium.

type ResourceScope = layout_style::style::reference_clip_path_operation::SvgClipResourceScope;
type LiveNode<'a> = layout_base::internal::layout_input::LiveNode<'a>;
use crate::layout_svg_resource_container::LayoutSVGResourceContainer;
use layout_base::internal::svg_resource_hooks::{SvgMarkerSlot, SvgPaintSlot};
use layout_style::style::computed_style::ComputedStyle;

/// Where the cycle walk resolves a resource `url()`: the document resource
/// snapshot (the copy path, deleted in phase LD R2) or the live TreeScope.
#[derive(Clone, Copy)]
pub(crate) enum Lookup<'t> {
    Snapshot(&'t layout_base::internal::layout_object_builder::LayoutObjectTree),
    Live,
}
impl Lookup<'_> {
    fn Resource<'a>(
        self,
        client: &'a LayoutObject,
        url: &str,
        scope: Option<ResourceScope>,
    ) -> Option<&'a LayoutSVGResourceContainer> {
        match self {
            Lookup::Snapshot(tree) => LookupResource(tree, client, url, scope)
                .map(|resource| unsafe { &*(resource as *const LayoutSVGResourceContainer) }),
            Lookup::Live => LiveResourceContainer(client, url, scope),
        }
    }
    fn ObjectForLiveNode<'a>(self, node: LiveNode<'a>) -> Option<&'a LayoutObject> {
        match self {
            Lookup::Snapshot(tree) => tree
                .GetLayoutObjectForNode(node.Id())
                .map(|object| unsafe { &*(object as *const LayoutObject) }),
            Lookup::Live => unsafe {
                layout_base::internal::layout_object::LayoutObjectFromNode(node).as_ref()
            },
        }
    }
    // The LayoutObject of the node with DOM id `id` in `context`'s Document.
    fn ObjectForNodeId<'a>(self, context: &'a LayoutObject, id: u64) -> Option<&'a LayoutObject> {
        match self {
            Lookup::Snapshot(tree) => tree
                .GetLayoutObjectForNode(id)
                .map(|object| unsafe { &*(object as *const LayoutObject) }),
            Lookup::Live => {
                let document = context.GetNode()?.GetDocument();
                let node = document.LiveNodeAt(document.FindNodeById(id)?);
                unsafe { layout_base::internal::layout_object::LayoutObjectFromNode(node).as_ref() }
            }
        }
    }
}

/// The fragment of a local resource IRI. External and encoded IRIs keep the
/// snapshot path's unsupported-layout signal.
fn LocalFragment(url: &str) -> &str {
    let Some(fragment) = url.strip_prefix('#') else {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "external SVG resource loading is not translated",
        ));
    };
    if fragment.contains('%') {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "encoded SVG fragment resource identity is not translated",
        ));
    }
    fragment
}

/// SVGResource::Target + ResourceContainerNoCycleCheck
/// (svg_resource.cc:125-136): `url` resolved in `scope` (the reference's
/// own SVGResourceScope, else the client's OriginatingTreeScope, which maps
/// a use instance to its corresponding element), then the target's
/// LayoutObject when it is a resource container.
pub(crate) fn LiveResourceContainer<'a>(
    client: &'a LayoutObject,
    url: &str,
    scope: Option<ResourceScope>,
) -> Option<&'a LayoutSVGResourceContainer> {
    let fragment = LocalFragment(url);
    let node = client.GetNode()?;
    let scope = scope.unwrap_or_else(|| node.SVGResourceScope());
    let target = node.SVGResourceTarget(scope, fragment)?;
    let object =
        unsafe { layout_base::internal::layout_object::LayoutObjectFromNode(target).as_ref() }?;
    AsResource(object).map(|resource| unsafe { &*(resource as *const LayoutSVGResourceContainer) })
}

/// SVGResource::ResourceContainer(client) (svg_resource.cc:138-157): the
/// live container, or None when `client` sees a cycle through it.
fn LiveResourceContainerFor<'a>(
    client: &'a LayoutObject,
    url: &str,
    scope: Option<ResourceScope>,
    identity: ResourceClientKind,
) -> Option<&'a LayoutSVGResourceContainer> {
    let resource = LiveResourceContainer(client, url, scope)?;
    ResourceHasNoCycleWithIdentity(Lookup::Live, resource, client, identity).then_some(resource)
}

fn MarkerReference(
    style: &ComputedStyle,
    slot: SvgMarkerSlot,
) -> *mut layout_style::style::style_svg_resource::StyleSVGResource {
    match slot {
        SvgMarkerSlot::kStart => style.MarkerStartResource(),
        SvgMarkerSlot::kMid => style.MarkerMidResource(),
        SvgMarkerSlot::kEnd => style.MarkerEndResource(),
    }
}

/// `style`'s `clip-path: url()` operation (ReferenceClipPathOperation).
fn ReferenceClipOf(
    style: &ComputedStyle,
) -> Option<&layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation> {
    let operation = unsafe { style.ClipPath()?.as_ref() }?;
    if operation.GetType() != layout_style::style::clip_path_operation::OperationType::kReference
    {
        return None;
    }
    Some(unsafe {
        &*(operation as *const dyn layout_style::style::clip_path_operation::ClipPathOperation
            as *const layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation)
    })
}

/// GetSVGResourceAsType<LayoutSVGResourceClipper>(client, clip_path)
/// (layout_svg_resource_clipper.h:96-111).
pub fn GetClipper<'a>(
    client: &'a LayoutObject,
    reference: &layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation,
) -> Option<&'a crate::layout_svg_resource_clipper::LayoutSVGResourceClipper> {
    let resource = LiveResourceContainerFor(
        client,
        &reference.Url().Utf8(),
        reference.ResourceScope(),
        ResourceClientKind::Element,
    )?;
    (resource.RuntimeClass()
        == layout_base::internal::layout_object::LayoutObjectClass::SvgResourceClipper)
        .then(|| crate::layout_svg_resource_container::Downcast(resource))
}

/// GetSVGResourceAsType<LayoutSVGResourceMasker> for one local mask-image
/// layer, through the layer's ImageResourceObserver client
/// (StyleMaskSourceImage::GetSVGResource / GetSVGResourceClient).
pub fn GetMasker<'a>(
    client: &'a LayoutObject,
    mask: &layout_style::style::style_mask_source_image::StyleMaskSourceImage,
) -> Option<&'a crate::layout_svg_resource_masker::LayoutSVGResourceMasker> {
    if !mask.IsLocal() {
        return None;
    }
    if mask.HasEncodedFragment() {
        std::panic::panic_any(foundation::UnsupportedLayout::new(
            "encoded SVG mask resource identity is not translated",
        ));
    }
    let resource = LiveResourceContainerFor(
        client,
        &format!("#{}", mask.NormalizedFragment()),
        mask.ResourceScope(),
        ResourceClientKind::ImageObserver,
    )?;
    (resource.RuntimeClass()
        == layout_base::internal::layout_object::LayoutObjectClass::SvgResourceMasker)
        .then(|| crate::layout_svg_resource_container::Downcast(resource))
}

/// GetSVGResourceAsType<LayoutSVGResourceFilter>(client, reference filter
/// operation) (svg_resources.cc, SVGElementResourceClient filter data).
pub fn GetFilter<'a>(
    client: &'a LayoutObject,
    reference: &layout_style::style::filter_operation::ReferenceFilterOperation,
) -> Option<&'a crate::layout_svg_resource_filter::LayoutSVGResourceFilter> {
    let resource = LiveResourceContainerFor(
        client,
        &reference.Url().Utf8(),
        None,
        ResourceClientKind::Element,
    )?;
    (resource.RuntimeClass()
        == layout_base::internal::layout_object::LayoutObjectClass::SvgResourceFilter)
        .then(|| crate::layout_svg_resource_container::Downcast(resource))
}

/// GetSVGResourceAsType<LayoutSVGResourcePaintServer>(client,
/// style.FillPaint().Resource() / StrokePaint().Resource())
/// (core/paint/svg_object_painter.cc).
pub fn GetPaintServer<'a>(
    client: &'a LayoutObject,
    slot: SvgPaintSlot,
) -> Option<&'a crate::layout_svg_resource_paint_server::LayoutSVGResourcePaintServer> {
    let style = client.StyleRef();
    let paint = match slot {
        SvgPaintSlot::kFill => style.FillPaint(),
        SvgPaintSlot::kStroke => style.StrokePaint(),
    };
    if !paint.HasUrl() {
        return None;
    }
    let resource = LiveResourceContainerFor(
        client,
        &paint.GetUrl().Utf8(),
        None,
        ResourceClientKind::Element,
    )?;
    resource
        .IsSVGPaintServer()
        .then(|| crate::layout_svg_resource_container::Downcast(resource))
}

/// GetSVGResourceAsType<LayoutSVGResourceMarker>(client,
/// style.Marker*Resource()) for a marker-supporting shape.
pub fn GetMarker<'a>(
    client: &'a LayoutObject,
    slot: SvgMarkerSlot,
) -> Option<&'a crate::layout_svg_resource_marker::LayoutSVGResourceMarker> {
    if !HasMarkerClient(client) {
        return None;
    }
    let reference = unsafe { MarkerReference(client.StyleRef(), slot).as_ref() }?;
    let resource = LiveResourceContainerFor(
        client,
        &reference.Url().Utf8(),
        None,
        ResourceClientKind::Element,
    )?;
    (resource.RuntimeClass()
        == layout_base::internal::layout_object::LayoutObjectClass::SvgResourceMarker)
        .then(|| crate::layout_svg_resource_container::Downcast(resource))
}

// Client registration (SVGResources::UpdateEffects / UpdatePaints /
// UpdateMarkers and Clear*, svg_resources.cc:103-205).

/// The local `url()` fragment of a style reference, or None for an IRI the
/// registry cannot name (registration never signals unsupported layout).
fn RegistrableFragment(url: &str) -> Option<&str> {
    url.strip_prefix('#').filter(|fragment| !fragment.contains('%'))
}

/// Each live resource container `style` references for `client`, with the
/// client identity it registers under, in CollectResources order
/// (layout_svg_resource_container.cc:214-238), then the mask layers.
fn ForEachStyleResource(
    client: &LayoutObject,
    style: &ComputedStyle,
    mut visit: impl FnMut(&LayoutSVGResourceContainer, ResourceClientKind),
) {
    let Some(node) = client.GetNode() else {
        return;
    };
    let mut resolve = |url: &str, scope: Option<ResourceScope>, kind: ResourceClientKind| {
        let Some(fragment) = RegistrableFragment(url) else {
            return;
        };
        let scope = scope.unwrap_or_else(|| node.SVGResourceScope());
        let Some(target) = node.SVGResourceTarget(scope, fragment) else {
            return;
        };
        let object = layout_base::internal::layout_object::LayoutObjectFromNode(target);
        if let Some(resource) = unsafe { object.as_ref() }.and_then(AsResource) {
            visit(resource, kind);
        }
    };
    if let Some(reference) = ReferenceClipOf(style) {
        resolve(
            &reference.Url().Utf8(),
            reference.ResourceScope(),
            ResourceClientKind::Element,
        );
    }
    for operation in style.Filter().Operations() {
        let operation = unsafe { &*operation.Get() };
        if operation.GetType() != layout_style::style::filter_operation::OperationType::kReference
        {
            continue;
        }
        let reference = unsafe {
            &*(operation as *const _
                as *const layout_style::style::filter_operation::ReferenceFilterOperation)
        };
        resolve(&reference.Url().Utf8(), None, ResourceClientKind::Element);
    }
    if HasMarkerClient(client) {
        for slot in [SvgMarkerSlot::kStart, SvgMarkerSlot::kMid, SvgMarkerSlot::kEnd] {
            if let Some(marker) = unsafe { MarkerReference(style, slot).as_ref() } {
                resolve(&marker.Url().Utf8(), None, ResourceClientKind::Element);
            }
        }
    }
    for paint in [style.FillPaint(), style.StrokePaint()] {
        if paint.HasUrl() {
            resolve(&paint.GetUrl().Utf8(), None, ResourceClientKind::Element);
        }
    }
    let mut layer = style.MaskLayers() as *const layout_style::style::fill_layer::FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        layer = current.Next();
        let Some(image) = (unsafe { current.GetImage().as_ref() }) else {
            continue;
        };
        let Some(mask) = layout_style::style::style_mask_source_image::MaskSourceImage(image)
        else {
            continue;
        };
        if !mask.IsLocal() || mask.HasEncodedFragment() {
            continue;
        }
        resolve(
            &format!("#{}", mask.NormalizedFragment()),
            mask.ResourceScope(),
            ResourceClientKind::ImageObserver,
        );
    }
}

/// SVGResources::UpdateEffects + UpdatePaints + UpdateMarkers for a client's
/// StyleDidChange: AddClient for the new style's resources, then
/// RemoveClient for the old style's (StyleSVGResource::AddClient /
/// RemoveClient, svg_resource.cc:38-56). Bookkeeping only: no client is
/// invalidated here.
pub fn ClientStyleDidChange(
    client: &LayoutObject,
    old_style: *const ComputedStyle,
    new_style: &ComputedStyle,
) {
    let Some(node) = client.DOMNodeHandle() else {
        return;
    };
    ForEachStyleResource(client, new_style, |resource, kind| {
        resource.AddClient(SVGResourceClientKey { node, kind })
    });
    if let Some(old_style) = unsafe { old_style.as_ref() } {
        ForEachStyleResource(client, old_style, |resource, kind| {
            resource.RemoveClient(SVGResourceClientKey { node, kind })
        });
    }
}

/// SVGResources::ClearEffects + ClearPaints + ClearMarkers.
pub fn ClientWillBeDestroyed(client: &LayoutObject) {
    let Some(node) = client.DOMNodeHandle() else {
        return;
    };
    ForEachStyleResource(client, client.StyleRef(), |resource, kind| {
        resource.RemoveClient(SVGResourceClientKey { node, kind })
    });
}

/// Whether `url` in `scope` resolves for `client` to `target`
/// (SVGElementResourceClient's ContainsResource).
fn NamesResource(
    client: &LayoutObject,
    url: &str,
    scope: Option<ResourceScope>,
    target: *const LayoutSVGResourceContainer,
) -> bool {
    RegistrableFragment(url).is_some()
        && LiveResourceContainer(client, url, scope).is_some_and(|found| std::ptr::eq(found, target))
}

/// SVGElementResourceClient::ResourceContentChanged
/// (svg_resources.cc:279-345) for `object`, a client of `resource`; the
/// mask observer client runs ImageResourceObserver::ImageChanged.
pub(crate) fn ResourceContentChanged(
    object: &mut LayoutObject,
    kind: ResourceClientKind,
    resource: &LayoutSVGResourceContainer,
) {
    if kind == ResourceClientKind::ImageObserver {
        object.SetShouldDoFullPaintInvalidation();
        object.SetNeedsPaintPropertyUpdate();
        return;
    }
    let target = resource as *const LayoutSVGResourceContainer;
    let (filter, paint, marker, clip) = {
        let client: &LayoutObject = object;
        let style = client.StyleRef();
        let mut filter = false;
        if style.HasFilter() {
            for operation in style.Filter().Operations() {
                let operation = unsafe { &*operation.Get() };
                if operation.GetType()
                    != layout_style::style::filter_operation::OperationType::kReference
                {
                    continue;
                }
                let reference = unsafe {
                    &*(operation as *const _
                        as *const layout_style::style::filter_operation::ReferenceFilterOperation)
                };
                filter |= NamesResource(client, &reference.Url().Utf8(), None, target);
            }
        }
        let mut paint = false;
        for server in [style.FillPaint(), style.StrokePaint()] {
            paint |= server.HasUrl() && NamesResource(client, &server.GetUrl().Utf8(), None, target);
        }
        let mut marker = false;
        for slot in [SvgMarkerSlot::kStart, SvgMarkerSlot::kMid, SvgMarkerSlot::kEnd] {
            if let Some(reference) = unsafe { MarkerReference(style, slot).as_ref() } {
                marker |= NamesResource(client, &reference.Url().Utf8(), None, target);
            }
        }
        let clip = ReferenceClipOf(style).is_some_and(|reference| {
            NamesResource(client, &reference.Url().Utf8(), reference.ResourceScope(), target)
        });
        (filter, paint, marker, clip)
    };
    if filter {
        // InvalidateFilterData: drop the filter data this filter holds for
        // the client.
        if let Some(key) =
            crate::layout_svg_resource_container::SVGResourceClientKey::ForElement(object)
        {
            resource.RemoveClientFromCache(key);
        }
        object.SetShouldDoFullPaintInvalidation();
    }
    if object.IsSVGResourceContainer() {
        let container: &LayoutObject = object;
        crate::layout_svg_resource_container::Downcast::<LayoutSVGResourceContainer>(container)
            .RemoveAllClientsFromCache();
        return;
    }
    if paint {
        // LayoutSVGInlineTexts use their parent's resources; invalidate the
        // whole <text>/<tspan> subtree.
        object.SetSubtreeShouldDoFullPaintInvalidation(
            foundation::PaintInvalidationReason::kSVGResource,
        );
    }
    let mut needs_layout = false;
    if marker {
        // Within layout a <marker> with a percentage length can invalidate
        // its clients if the viewport has changed. Skip layout invalidation
        // (LocalFrameView::IsInPerformLayout: a layout pass is active).
        let in_perform_layout =
            layout_base::internal::layout_pass_scope::LayoutPassScope::WithSVGResourceTree(|_| ())
                .is_some();
        if in_perform_layout {
            object.SetShouldDoFullPaintInvalidation();
        } else {
            needs_layout = true;
        }
        // SetNeedsBoundariesUpdate: the shape's marker bounds are rebuilt by
        // its next layout.
    }
    if clip {
        object.SetSubtreeShouldDoFullPaintInvalidation(
            foundation::PaintInvalidationReason::kSubtree,
        );
        object.SetNeedsPaintPropertyUpdate();
    }
    // ReferenceOffsetPathOperation clients: offset-path url() is not
    // represented in ComputedStyle yet.
    MarkForLayoutAndParentResourceInvalidation(object, needs_layout);
}

/// LayoutSVGResourceContainer::MarkForLayoutAndParentResourceInvalidation
/// (layout_svg_resource_container.cc:374-386). InvalidateDependentElements
/// (SVGElement::NotifyIncomingReferences) is the DOM's incoming-reference
/// walk; the document resource owner still runs it.
pub(crate) fn MarkForLayoutAndParentResourceInvalidation(
    object: &mut LayoutObject,
    needs_layout: bool,
) {
    if needs_layout {
        object.SetNeedsLayoutAndFullPaintInvalidation(
            &raw const layout_base::internal::layout_invalidation_reason::kSvgResourceInvalidated,
        );
    }
    InvalidateAncestorChainResources(object);
}

/// layout_svg_resource_container.cc:357-372.
fn InvalidateAncestorChainResources(object: &LayoutObject) {
    let mut current = object.Parent() as *const LayoutObject;
    while let Some(ancestor) = unsafe { current.as_ref() } {
        if ancestor.IsSVGResourceContainer() {
            // This will process the rest of the ancestors.
            crate::layout_svg_resource_container::Downcast::<LayoutSVGResourceContainer>(ancestor)
                .RemoveAllClientsFromCache();
            break;
        }
        current = ancestor.Parent() as *const LayoutObject;
    }
}
