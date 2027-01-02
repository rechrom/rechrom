use crate::*;

pub fn Intersect(mut a: PaintRect, b: &PaintRect) -> PaintRect {
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    a.x = a.x.max(b.x);
    a.y = a.y.max(b.y);
    a.width = (right - a.x).max(0.0);
    a.height = (bottom - a.y).max(0.0);
    a
}

pub fn SvgViewBoxTransform(fragment: &FragmentPaintData) -> Option<TransformMatrix> {
    (fragment.paint.SourceKind() == NodeKind::kSvgRoot)
        .then(|| {
            fragment
                .GetLayoutObject()?
                .PaintSvgViewport()
                .map(|v| v.content_transform)
        })
        .flatten()
}

// Source: core/paint/svg_root_painter.cc:22-65,
// SVGRootPainter::PixelSnappedSize/TransformToPixelSnappedBorderBox. The
// caller supplies context_.current.paint_offset after PaintOffsetTranslation
// (LOCAL to the svg root's LocalBorderBox transform), so this consumes only
// the retained subpixel accumulation. DOM geometry uses SvgViewBoxTransform
// above and intentionally remains unsnapped.
pub fn SvgTransformToPixelSnappedBorderBox(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    pixel_snap_scale: f64,
) -> Option<TransformMatrix> {
    if fragment.paint.SourceKind() != NodeKind::kSvgRoot {
        return None;
    }
    let viewport = fragment.GetLayoutObject()?.PaintSvgViewport()?;
    Some(TransformToPixelSnappedBorderBox(
        &viewport,
        fragment.ViewSize(),
        paint_offset,
        pixel_snap_scale,
    ))
}

fn TransformToPixelSnappedBorderBox(
    viewport: &layout::result::SvgViewportGeometry,
    size: Size,
    paint_offset: Offset,
    pixel_snap_scale: f64,
) -> TransformMatrix {
    let snapped = PixelSnappedRect(
        &PaintRect {
            x: paint_offset.x,
            y: paint_offset.y,
            width: size.width,
            height: size.height,
        },
        pixel_snap_scale,
    );
    let snapped_width = snapped.width;
    let snapped_height = snapped.height;
    let mut offset_to_border_box = TranslationTransform(snapped.x, snapped.y);
    if size.width != 0.0 && size.height != 0.0 {
        let scale = if viewport.is_document_element {
            Some((
                snapped_width / size.width,
                snapped_height / size.height,
            ))
        } else if viewport.inline_root_pixel_snapping_scale_adjustment
            && (size.width > snapped_width || size.height > snapped_height)
        {
            let scale_x = snapped_width / size.width;
            let scale_y = snapped_height / size.height;
            let uniform_scale = scale_x.min(scale_y);
            let scaled_width = size.width * uniform_scale;
            let scaled_height = size.height * uniform_scale;
            if snapped_width - scaled_width > 1.0 || snapped_height - scaled_height > 1.0 {
                Some((scale_x, scale_y))
            } else {
                Some((uniform_scale, uniform_scale))
            }
        } else {
            None
        };
        if let Some((scale_x, scale_y)) = scale {
            let mut scale = TransformMatrix::default();
            scale.values[0] = scale_x;
            scale.values[5] = scale_y;
            offset_to_border_box = MultiplyTransforms(&offset_to_border_box, &scale);
        }
    }
    MultiplyTransforms(&offset_to_border_box, &viewport.content_transform)
}

/// The location half of FragmentPaintPropertyTreeBuilder::UpdateForSelf for
/// one fragment: `context_.current.paint_offset` after UpdateForObjectLocation
/// and the transform steps (paint_property_tree_builder.cc:3957-4028,
/// 738-803, 4143-4168, UpdateTransform / UpdateTransformForSVGChild), LOCAL to
/// the fragment's local border box transform node, and the matrices of the
/// transform nodes the fragment creates, each in its property parent's
/// space. Clips, effects and logical paint parenting do not change it.
#[derive(Clone)]
pub struct FragmentGeometry {
    /// context_.current.paint_offset, which FragmentData::PaintOffset()
    /// stores (fragment_data.h:32-38).
    pub paint_offset: Offset,
    pub applies_paint_offset_translation: bool,
    pub directly_composited_container_paint_offset_subpixel_delta: Offset,
    /// Paint offset captured immediately before StickyTranslation. Chromium
    /// records this in CompositorStickyConstraint while the transform matrix
    /// receives the rounded sum of this value and StickyPositionOffset.
    pub sticky_pixel_snap_offset: Offset,
    /// The object's own transform node matrices in creation order
    /// (PaintOffsetTranslation, StickyTranslation, Translate / Rotate /
    /// Scale / Offset / Transform or SvgLocalTransform, the SVG shape's local
    /// matrix, TextCombineTransform), each the node's `matrix` in the space
    /// of the node before it. Keep the role with its matrix so the slot
    /// writer never has to reconstruct the sequence from live objects.
    pub transforms: Vec<(PaintPropertyRole, TransformMatrix)>,
}

// Source: paint_property_tree_builder.cc:558-578. The local-subframe
// LayoutView branch remains unsupported until the frame-tree relationship is
// an explicit Layout boundary fact.
pub fn NeedsIsolationNodes(fragment: &FragmentPaintData) -> bool {
    fragment.paint.PaintLayerClientId() != 0
        && (fragment.GetLayoutObject().is_some_and(LayoutObject::ShouldApplyPaintContainment)
            || (fragment.GetLayoutObject().is_some_and(|object| object.ShouldApplyStyleContainment()
                && object.ShouldApplyLayoutContainment())))
}

pub fn IsSvgLayoutChild(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::kSvgGroup
            | NodeKind::kSvgHiddenContainer
            | NodeKind::kSvgResourceClipper
            | NodeKind::kSvgResourceMasker
            | NodeKind::kSvgResourceGradient
            | NodeKind::kSvgResourcePattern
            | NodeKind::kSvgResourceFilter
            | NodeKind::kSvgResourceMarker
            | NodeKind::kSvgForeignObject
            | NodeKind::kSvgText
            | NodeKind::kSvgInline
            | NodeKind::kSvgTSpan
            | NodeKind::kSvgTextPath
            | NodeKind::kSvgShape
            | NodeKind::kSvgImage
            | NodeKind::kSvgViewportContainer
    )
}

/// The object's live `ComputedStyle` (`object.StyleRef()`), which
/// PaintPropertyTreeBuilder and PrePaintTreeWalk read directly
/// (paint_property_tree_builder.cc, pre_paint_tree_walk.cc). None for a slot
/// without a source object.
#[inline]
pub fn SourceStyle(fragment: &FragmentPaintData) -> Option<&ComputedStyle> {
    if fragment.paint.HasSource() {
        fragment.Style()
    } else {
        None
    }
}

pub(crate) fn HasReferenceFilterOrReflection(style: &ComputedStyle) -> bool {
    style.HasReferenceFilter() || style.HasBoxReflect()
}

pub fn HasSupportedDirectCompositingReasons(fragment: &FragmentPaintData) -> bool {
    !CompositingReasonFinder::DirectReasonsForPaintProperties(fragment).IsEmpty()
}

pub(crate) fn IsBackfaceHidden(style: &ComputedStyle) -> bool {
    style.BackfaceVisibility() == style_values::EBackfaceVisibility::kHidden
}

/// The LayoutBox an Offset (motion-path) node resolves against: Chromium's
/// UpdateOffset reads `To<LayoutBox>(object_)` (paint_property_tree_builder.cc
/// NeedsOffset / UpdateOffset). Only a box whose style has an offset has one.
pub(crate) fn OffsetLayoutBox<'a>(
    fragment: &'a FragmentPaintData,
    style: &ComputedStyle,
) -> Option<&'a layout::object::LayoutBox> {
    if !style.HasOffset() {
        return None;
    }
    let object = fragment.GetLayoutObject()?;
    unsafe { foundation::DynamicTo::<layout::object::LayoutBox>(object).as_ref() }
}

pub(crate) fn HasOffsetTransform(fragment: &FragmentPaintData, style: &ComputedStyle) -> bool {
    OffsetLayoutBox(fragment, style).is_some()
}

/// UpdateOffset's motion-path matrix: `style.ApplyTransform(matrix, &box,
/// ComputeReferenceBox(box), kExcludeTransformOperations,
/// kExcludeTransformOrigin, kIncludeMotionPath,
/// kExcludeIndependentTransformProperties)` (paint_property_tree_builder.cc
/// UpdateOffset; ComputedStyle::ApplyTransform). Resolved only while the
/// node's transform updates; the node stores the matrix.
pub(crate) fn OffsetTransform(fragment: &FragmentPaintData, style: &ComputedStyle) -> Option<PaintTransform> {
    use layout_style::style::style_transform::{
        ApplyIndependentTransformProperties, ApplyMotionPath, ApplyTransformOperations,
        ApplyTransformOrigin,
    };
    let layout_box = OffsetLayoutBox(fragment, style)?;
    let reference_box = layout::object::ComputeReferenceBoxForLayoutBox(layout_box);
    let mut offset = gfx::Transform::default();
    style.ApplyTransformPhysicalRect(
        &mut offset,
        Some(layout_box),
        &reference_box,
        ApplyTransformOperations::kExcludeTransformOperations,
        ApplyTransformOrigin::kExcludeTransformOrigin,
        ApplyMotionPath::kIncludeMotionPath,
        ApplyIndependentTransformProperties::kExcludeIndependentTransformProperties,
    );
    let mut transform = PaintTransform::default();
    layout_style_paint::style_paint_values::PushMatrix(&mut transform, offset);
    Some(transform)
}

// Source: paint_property_tree_builder.cc NeedsTransform / NeedsTranslate /
// NeedsRotate / NeedsScale / NeedsOffset over `object.StyleRef()`.
pub(crate) fn HasTransformPayload(fragment: &FragmentPaintData, style: &ComputedStyle) -> bool {
    !style.Translate().is_null()
        || !style.Rotate().is_null()
        || !style.Scale().is_null()
        || style.HasTransformOperations()
        || HasOffsetTransform(fragment, style)
}

/// The transform operations of one transform role, converted from the live
/// style. Called only while the role's node updates (NeedsPaintPropertyUpdate
/// or a direct transform update), never per paint read; the node stores the
/// resolved matrix.
pub fn TransformPayloadForRole(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    role: PaintPropertyRole,
) -> Option<PaintTransform> {
    use layout_style_paint::style_paint_values as convert;
    match role {
        PaintPropertyRole::Translate => convert::Translate(style),
        PaintPropertyRole::Rotate => convert::Rotate(style),
        PaintPropertyRole::Scale => convert::Scale(style),
        PaintPropertyRole::Offset => OffsetTransform(fragment, style),
        PaintPropertyRole::Transform => convert::Transform(style),
        _ => None,
    }
}

// CompositorAnimations::CanStartTransformAnimationOnCompositorForSVG
// (compositor_animations.cc:210-219,1165-1216). Both the node builder and
// the keyframe binding need the same eligibility and SVG reference space.
pub fn SvgTransformAnimationReferenceBox(object: &LayoutObject) -> Option<gfx::RectF> {
    let svg = object.SvgLayout()?;
    if object.StyleRef().EffectiveZoom() != 1.0
        || svg.HasAdditionalTransform(object)
        || object.TransformAffectsVectorEffect()
    {
        return None;
    }
    let mut current = Some(object);
    while let Some(ancestor) = current {
        if ancestor.IsSVGResourceContainer() {
            return None;
        }
        current = unsafe { ancestor.Parent().as_ref() };
    }
    Some(svg.TransformReferenceBox(object))
}

// paint_property_tree_builder.cc:1230-1257 and transform_helper.cc:173-184.
// The layout matrix already includes its pivot. Only split it for an
// eligible animation, whose samples replace the matrix but keep the pivot.
pub(crate) fn TransformAndOriginForSVGChild(
    object: &LayoutObject,
) -> Option<(TransformMatrix, [f64; 3])> {
    let reference = SvgTransformAnimationReferenceBox(object)?;
    let origin = object.StyleRef().GetTransformOrigin();
    let x = foundation::FloatValueForLength(origin.X(), reference.width()) + reference.x();
    let y = foundation::FloatValueForLength(origin.Y(), reference.height()) + reference.y();
    Some((
        object.SvgLayout()?.TransformWithoutOrigin(object, reference),
        [f64::from(x), f64::from(y), 0.0],
    ))
}

// paint_property_tree_builder.cc:1310-1323,1440. The property node owns
// its pivot separately: cc replaces only the local matrix on each sample.
// Flat geometry consumers still need the matrix with its pivot applied.
pub fn TransformAndOrigin(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    role: PaintPropertyRole,
    paint_offset: Offset,
    reference: paint_artifact::geometry_mapper::TransformReferenceRect,
) -> (TransformMatrix, [f64; 3]) {
    let matrix = TransformPayloadForRole(fragment, style, role)
        .map(|value| ResolvePaintTransform(&value, reference.size))
        .unwrap_or_default();
    let origin = layout_style_paint::style_paint_values::TransformOrigin(style);
    let x = paint_offset.x + reference.offset.x + origin.pixels.x
        + reference.size.width * origin.percentages.x / 100.0;
    let y = paint_offset.y + reference.offset.y + origin.pixels.y
        + reference.size.height * origin.percentages.y / 100.0;
    (matrix, [x, y, origin.z])
}

/// `ComputedStyle::GetTransformOrigin()` for an object with any transform
/// role (paint_property_tree_builder.cc TransformOrigin()).
pub fn TransformOriginForStyle(style: &ComputedStyle) -> Option<PaintTransformOrigin> {
    (!style.Translate().is_null()
        || !style.Rotate().is_null()
        || !style.Scale().is_null()
        || style.HasTransformOperations()
        || style.HasOffset())
    .then(|| layout_style_paint::style_paint_values::TransformOrigin(style))
}

/// `ComputedStyle::UsedTransformBox(kLayoutBox)` (ComputedStyle::
/// TransformReferenceBox, paint_property_tree_builder.cc UpdateTransform).
pub fn TransformReferenceBoxForStyle(style: &ComputedStyle) -> PaintTransformReferenceBox {
    use style_values::ETransformBox;
    use layout_style::style::style_transform::TransformBoxContext;
    match style.UsedTransformBox(TransformBoxContext::kLayoutBox) {
        ETransformBox::kContentBox => PaintTransformReferenceBox::kContentBox,
        ETransformBox::kBorderBox => PaintTransformReferenceBox::kBorderBox,
        ETransformBox::kFillBox | ETransformBox::kStrokeBox | ETransformBox::kViewBox => {
            panic!("layout transform-box must be normalized to content-box or border-box")
        }
    }
}

// Source: paint_property_tree_builder.cc:1326-1410,1601-1714. These roles are
// created independently and in this exact order. A direct reason or active
// animation retains an identity slot even when the current style value is
// absent, matching NeedsIndividualTransform/NeedsTransform.
pub fn TransformPropertyRoles(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
) -> Vec<PaintPropertyRole> {
    if IsSvgLayoutChild(fragment.paint.SourceKind()) {
        return Vec::new();
    }
    let mut roles = Vec::new();
    for (role, has_style_value, has_active_animation) in [
        (
            PaintPropertyRole::Translate,
            !style.Translate().is_null(),
            style.HasCurrentTranslateAnimation(),
        ),
        (
            PaintPropertyRole::Rotate,
            !style.Rotate().is_null(),
            style.HasCurrentRotateAnimation(),
        ),
        (
            PaintPropertyRole::Scale,
            !style.Scale().is_null(),
            style.HasCurrentScaleAnimation(),
        ),
    ] {
        if has_style_value
            || has_active_animation
            || !CompositingReasonFinder::TransformReasons(fragment, role, false).IsEmpty()
        {
            roles.push(role);
        }
    }
    if HasOffsetTransform(fragment, style) {
        roles.push(PaintPropertyRole::Offset);
    }
    if style.HasTransformOperations()
        || style.HasCurrentTransformAnimation()
        || style.Preserves3D()
        || IsBackfaceHidden(style)
        || !CompositingReasonFinder::TransformReasons(fragment, PaintPropertyRole::Transform, false)
            .IsEmpty()
    {
        roles.push(PaintPropertyRole::Transform);
    }
    roles
}

// Source: paint_property_tree_builder.cc:609-702. Canvas draw-element,
// anchor-position scroll adjustment, resizer-only overflow controls,
// frozen embedded frames, local-subframe isolation and direct compositing
// reasons not represented by the typed boundary remain explicitly
// unsupported; no style/display proxy is substituted for them.
pub fn NeedsPaintOffsetTranslation(fragment: &FragmentPaintData, style: Option<&ComputedStyle>) -> bool {
    let Some(object) = fragment.GetLayoutObject() else {
        return false;
    };
    NeedsPaintOffsetTranslationForObject(fragment, object, style, object.HasStickyPaintConstraint())
}

fn NeedsPaintOffsetTranslationForObject(
    fragment: &FragmentPaintData,
    object: &LayoutObject,
    style: Option<&ComputedStyle>,
    needs_sticky_translation: bool,
) -> bool {
    if !object.IsBoxModelObject() || object.IsSVGChild() {
        return false;
    }
    if object.IsLayoutView() || needs_sticky_translation {
        return true;
    }
    let Some(style) = style else {
        return false;
    };
    if NeedsIsolationNodes(fragment)
        || HasTransformPayload(fragment, style)
        || fragment.ViewHasScrollContainer()
        || crate::reasons::NeedsAnchorPositionScrollAdjustment(fragment)
        || fragment.ViewScrollbarsPaintAsOverlay().is_some()
        || fragment.paint.SourceKind() == NodeKind::kSvgRoot
        || (fragment.paint.PaintLayerClientId() != 0
            && (HasReferenceFilterOrReflection(style) || style.HasBackdropFilter()))
        || crate::reasons::IsFixedToView(fragment)
    {
        return true;
    }
    if HasSupportedDirectCompositingReasons(fragment) || IsBackfaceHidden(style) {
        return !object.IsLayoutInline() || fragment.paint.PaintLayerIsSelfPainting();
    }
    false
}

// Source: cull_rect_updater.cc:129-140 and
// cc/paint/filter_operations.cc:90-159. Reference and reflection filters keep
// their moving-pixel classification even when their raster owner is
// explicitly unsupported; they must never fall back to a guessed finite
// outset.
pub fn HasFilterThatMovesPixels(filters: &[PaintFilterOperation]) -> bool {
    filters.iter().any(|filter| {
        matches!(
            filter.r#type,
            PaintFilterType::kBlur
                | PaintFilterType::kDropShadow
                | PaintFilterType::kReference
                | PaintFilterType::kBoxReflect
        )
    })
}

pub fn HasPerspective(matrix: &TransformMatrix) -> bool {
    matrix.values[3] != 0.0
        || matrix.values[7] != 0.0
        || matrix.values[11] != 0.0
        || matrix.values[15] != 1.0
}

pub(crate) fn IsScaleOrTranslation(matrix: &TransformMatrix) -> bool {
    let v = matrix.values;
    v[1] == 0.0
        && v[2] == 0.0
        && v[3] == 0.0
        && v[4] == 0.0
        && v[6] == 0.0
        && v[7] == 0.0
        && v[8] == 0.0
        && v[9] == 0.0
        && v[11] == 0.0
        && v[15] == 1.0
}

// Source: paint_property_tree_builder.cc:704-736.
pub fn CanPropagateSubpixelAccumulation(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
) -> (bool, bool) {
    if fragment.paint.PaintLayerClientId() == 0 {
        return (true, true);
    }
    let direct = CompositingReasonFinder::DirectReasonsForPaintProperties(fragment);
    if !direct
        .Intersection(foundation::CompositingReasonCombos::kPreventingSubpixelAccumulationReasons)
        .IsEmpty()
        || style.HasCurrentTransformAnimation()
        || style.HasCurrentScaleAnimation()
        || style.HasCurrentRotateAnimation()
    {
        return (false, false);
    }
    // Only an object with a transform-related property has a layer transform
    // (paint_property_tree_builder.cc:716-733 reads PaintLayer::Transform()).
    if !HasTransformPayload(fragment, style) {
        return (true, true);
    }
    let translate = TransformPayloadForRole(fragment, style, PaintPropertyRole::Translate);
    let rotate = TransformPayloadForRole(fragment, style, PaintPropertyRole::Rotate);
    let scale = TransformPayloadForRole(fragment, style, PaintPropertyRole::Scale);
    let transform = TransformPayloadForRole(fragment, style, PaintPropertyRole::Transform);
    let offset = OffsetTransform(fragment, style);
    let matrix = [
        translate.as_ref(),
        rotate.as_ref(),
        scale.as_ref(),
        offset.as_ref(),
        transform.as_ref(),
    ]
    .into_iter()
    .flatten()
    .fold(TransformMatrix::default(), |matrix, transform| {
        MultiplyTransforms(&matrix, &ResolvePaintTransform(transform, fragment.ViewSize()))
    });
    if !IsScaleOrTranslation(&matrix) {
        return (false, false);
    }
    (matrix.values[0] == 1.0, matrix.values[5] == 1.0)
}

// Source: paint_property_tree_builder.cc FragmentPaintPropertyTreeBuilder::
// UpdateForObjectLocation (4143-4168: UpdatePaintOffset 3957-4028,
// UpdateForPaintOffsetTranslation 738-803, the sticky reset), then the
// transform steps of UpdateForSelf (UpdateStickyTranslation, UpdateTranslate
// / Rotate / Scale / Offset / Transform, UpdateTransformForSVGChild). The
// paint offset accumulates LOCALLY: `parent_paint_offset` is the context the
// paint parent handed this object (its children's
// `context_.current.paint_offset`, ChildGeometryOrigin), to which
// UpdatePaintOffset adds the location; PaintOffsetTranslation takes the
// rounded part and leaves the subpixel accumulation (or nothing, when it
// cannot propagate), StickyTranslation takes the rounded total, and an SVG
// local transform resets it.
pub fn ResolveFragmentGeometry(
    fragment: &FragmentPaintData,
    // The fragment's offset in its paint-tree parent
    // (PaintFragmentCursor::ViewOffsetInContainer).
    link_offset: Offset,
    parent_paint_offset: Offset,
    inherited_directly_composited_subpixel_delta: Offset,
) -> FragmentGeometry {
    let mut transforms = Vec::new();
    let location = ResolveFragmentTransforms(
        fragment,
        Offset {
            x: parent_paint_offset.x + link_offset.x,
            y: parent_paint_offset.y + link_offset.y,
        },
        Offset::default(),
        |role, matrix| transforms.push((role, matrix)),
    );
    let mut delta = inherited_directly_composited_subpixel_delta;
    if !location.propagate.0 {
        delta.x = 0.0;
    }
    if !location.propagate.1 {
        delta.y = 0.0;
    }
    FragmentGeometry {
        paint_offset: location.paint_offset,
        applies_paint_offset_translation: location.paint_offset_translation.is_some(),
        directly_composited_container_paint_offset_subpixel_delta: delta,
        sticky_pixel_snap_offset: location.sticky_pixel_snap_offset,
        transforms,
    }
}

/// Residual offset in the caller's space after the object's transform steps.
pub struct FragmentLocation {
    pub paint_offset: Offset,
    pub paint_offset_translation: Option<Offset>,
    pub starts_svg_space: bool,
    sticky_pixel_snap_offset: Offset,
    propagate: (bool, bool),
}

/// UpdateForObjectLocation and UpdateForSelf in property creation order.
/// PrePaint starts in the local property space (zero delta). Client rects
/// append directly to their existing ancestor stack, expressing each matrix
/// relative to the flat origin until a translation resets that origin.
pub fn ResolveFragmentTransforms(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    mut property_space_delta: Offset,
    mut emit: impl FnMut(PaintPropertyRole, TransformMatrix),
) -> FragmentLocation {
    let mut location = FragmentLocation {
        paint_offset,
        paint_offset_translation: None,
        starts_svg_space: false,
        sticky_pixel_snap_offset: Offset::default(),
        propagate: (true, true),
    };
    if !fragment.ViewEstablishesPaintState() {
        return location;
    }
    let Some(object) = fragment.GetLayoutObject() else {
        return location;
    };
    let style = SourceStyle(fragment);
    // NeedsStickyTranslation (paint_property_tree_builder.cc:579-584)
    // tests the box's constraints. Zero displacement still owns a node.
    let sticky = object.HasStickyPaintConstraint();
    if NeedsPaintOffsetTranslationForObject(fragment, object, style, sticky) {
        // UpdateForPaintOffsetTranslation (738-803) rounds in layout
        // pixels, even on high-DPR devices. Discard the residual on axes
        // that cannot carry subpixel accumulation across this node.
        let translation = Offset {
            x: SnapToPixel(paint_offset.x + property_space_delta.x, 1.0) - property_space_delta.x,
            y: SnapToPixel(paint_offset.y + property_space_delta.y, 1.0) - property_space_delta.y,
        };
        emit(
            PaintPropertyRole::PaintOffsetTranslation,
            TranslationTransform(translation.x, translation.y),
        );
        location.paint_offset_translation = Some(translation);
        location.propagate = if NeedsIsolationNodes(fragment) {
            (false, false)
        } else {
            style.map_or((true, true), |style| CanPropagateSubpixelAccumulation(fragment, style))
        };
        location.paint_offset.x = if location.propagate.0 { paint_offset.x - translation.x } else { 0.0 };
        location.paint_offset.y = if location.propagate.1 { paint_offset.y - translation.y } else { 0.0 };
        property_space_delta = Offset::default();
    }
    if sticky {
        // UpdateStickyTranslation (917-940, 4150-4157). Keep the pre-snap
        // offset for the compositor and only the remainder for descendants.
        let sticky_offset = object.StickyPaintOffset();
        assert!(sticky_offset.x.is_finite() && sticky_offset.y.is_finite(), "sticky offset must be finite");
        location.sticky_pixel_snap_offset = location.paint_offset;
        let total = Offset {
            x: location.paint_offset.x + sticky_offset.x,
            y: location.paint_offset.y + sticky_offset.y,
        };
        let rounded = Offset {
            x: SnapToPixel(total.x, 1.0),
            y: SnapToPixel(total.y, 1.0),
        };
        emit(
            PaintPropertyRole::StickyTranslation,
            TranslationTransform(rounded.x, rounded.y),
        );
        location.paint_offset = Offset {
            x: total.x - rounded.x,
            y: total.y - rounded.y,
        };
    }
    if let Some(transform) = object.PaintSvgLocalTransform() {
        emit(PaintPropertyRole::SvgLocalTransform, transform);
        // UpdateTransformForSVGChild (paint_property_tree_builder.cc:1267-1270).
        // foreignObject paints its HTML contents at PhysicalLocation *inside*
        // the local SVG transform, including when the transform undoes zoom.
        if !object.IsSVGForeignObject() {
            location.paint_offset = Offset::default();
            location.starts_svg_space = true;
        }
    } else if let Some(style) = style {
        let roles = TransformPropertyRoles(fragment, style);
        if !roles.is_empty() {
            let reference_rect = ResolveTransformReferenceRect(
                TransformReferenceBoxForStyle(style),
                fragment.ViewSize(),
                fragment.Borders(),
                fragment.Padding(),
            );
            let transform_origin = TransformOriginForStyle(style);
            let local = Offset {
                x: location.paint_offset.x + property_space_delta.x,
                y: location.paint_offset.y + property_space_delta.y,
            };
            for role in roles {
                let payload = TransformPayloadForRole(fragment, style, role);
                let mut matrix = payload.as_ref().map_or_else(TransformMatrix::default, |transform| {
                    ResolveLocalTransformAroundReferenceBox(
                        transform,
                        local,
                        reference_rect,
                        transform_origin.as_ref(),
                    )
                });
                if property_space_delta.x != 0.0 || property_space_delta.y != 0.0 {
                    matrix = MultiplyTransforms(
                        &TranslationTransform(-property_space_delta.x, -property_space_delta.y),
                        &matrix,
                    );
                }
                emit(role, matrix);
            }
        }
    }
    if let Some(matrix) = object.PaintSvgShape().and_then(|shape| shape.local_transform) {
        emit(PaintPropertyRole::SvgLocalTransform, matrix);
    }
    if let Some(text_combine) = object.PaintTextCombine() {
        emit(
            PaintPropertyRole::TextCombineTransform,
            TextCombineTransform(&text_combine, location.paint_offset),
        );
    }
    location
}

// layout_text_combine.cc:189-212. Keep the anonymous wrapper's canvas
// transform as a real PrePaint transform; canonical record and raster replay
// already consume this typed matrix path.
pub fn TextCombineTransform(data: &TextCombinePaintData, paint_offset: Offset) -> TransformMatrix {
    let around = |matrix: TransformMatrix, pivot: Offset| {
        MultiplyTransforms(
            &TranslationTransform(pivot.x, pivot.y),
            &MultiplyTransforms(&matrix, &TranslationTransform(-pivot.x, -pivot.y)),
        )
    };
    let mut output = TransformMatrix::default();
    if data.synthetic_oblique {
        let mut skew = TransformMatrix::default();
        skew.values[1] = (-15.0_f64).to_radians().tan();
        let inline_offset = data
            .scale_x
            .map_or(0.0, |scale_x| data.inline_spacing / scale_x);
        output = MultiplyTransforms(
            &output,
            &around(
                skew,
                Offset {
                    x: paint_offset.x + inline_offset,
                    y: paint_offset.y + data.text_top_offset,
                },
            ),
        );
    }
    if let Some(scale_x) = data.scale_x {
        let mut scale = TransformMatrix::default();
        scale.values[0] = scale_x;
        output = MultiplyTransforms(&output, &around(scale, paint_offset));
    }
    output
}

/// The `context_.current.paint_offset` an object hands its children, LOCAL
/// to its contents transform: its own paint offset, reset by an SVG root
/// (UpdateReplacedContentTransform, paint_property_tree_builder.cc:3420-3426:
/// "SVG painters don't use paint offset. The paint offset is baked into the
/// transform node instead.") and moved by ScrollOrigin below a
/// ScrollTranslation (UpdateScrollAndScrollTranslation, 3556-3561). The
/// scroll offset itself never enters it: ScrollTranslation alone moves the
/// scroll contents.
pub fn ChildGeometryOrigin(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    scroll_origin: Option<Offset>,
) -> Offset {
    let mut child = if fragment.paint.HasSource()
        && fragment.paint.SourceKind() == NodeKind::kSvgRoot
    {
        Offset::default()
    } else {
        paint_offset
    };
    if let Some(origin) = scroll_origin {
        child.x += origin.x;
        child.y += origin.y;
    }
    child
}

/// The paint offset the child's UpdatePaintOffset starts from, given the
/// context `child_paint_offset` its paint parent hands it. SVG shapes,
/// groups and nested viewports are positioned by their SVG local transforms
/// only: their paint offset stays zero (LayoutSVGModelObject is no LayoutBox,
/// so UpdatePaintOffset adds no location, and an SVG root's children start
/// at the zero ChildGeometryOrigin), whatever offset the fragment boundary
/// reports for them.
pub fn ResolveChildGeometryOrigin(
    child: &FragmentPaintData,
    // The child's offset in this parent (PaintFragmentCursor::ViewOffsetInContainer).
    child_link_offset: Offset,
    child_paint_offset: Offset,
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
        // ResolveFragmentGeometry adds the link offset back: zero.
        Offset {
            x: -child_link_offset.x,
            y: -child_link_offset.y,
        }
    } else {
        child_paint_offset
    }
}

fn PixelSnapScale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

pub fn SnapToPixel(value: f64, scale: f64) -> f64 {
    let scale = PixelSnapScale(scale);
    (value * scale + 0.5).floor() / scale
}

/// core/layout/geometry/physical_rect.h:157-167,228-230,
/// core/paint/box_painter_base.cc:1043,1251. Blink snaps the offset and
/// the size in device space. Rechrom retains CSS paint coordinates, so
/// project the local rect through the device scale before snapping.
pub fn PixelSnappedRect(rect: &PaintRect, scale: f64) -> PaintRect {
    let scale = PixelSnapScale(scale);
    let unit = |value: f64| foundation::LayoutUnit::FromDoubleRound(value * scale);
    let snapped = foundation::ToPixelSnappedRect(foundation::PhysicalRect::from_units(
        unit(rect.x),
        unit(rect.y),
        unit(rect.width),
        unit(rect.height),
    ));
    PaintRect {
        x: snapped.x() as f64 / scale,
        y: snapped.y() as f64 / scale,
        width: snapped.width() as f64 / scale,
        height: snapped.height() as f64 / scale,
    }
}

/// MaskClip's FloatRoundedRect(ToEnclosingRect(combined_clip))
/// (paint_property_tree_builder.cc UpdateEffect).
pub fn EnclosingMaskClipRect(rect: PaintRect) -> PaintRect {
    rect.enclosing()
}

pub(crate) fn Union(a: PaintRect, b: &PaintRect) -> PaintRect {
    let left = a.x.min(b.x);
    let top = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    PaintRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

pub(crate) fn ResolveReflectionOffset(filter: &PaintFilterOperation, basis: f64) -> f64 {
    filter
        .reflection_offset_calculation
        .as_ref()
        .map(|calculation| {
            calculation.Evaluate(basis as f32, &foundation::EvaluationInput::default()) as f64
        })
        .unwrap_or_else(|| {
            filter.reflection_offset + basis * filter.reflection_offset_percentage / 100.0
        })
}

// Source: paint_property_tree_builder.cc:2894-2926.
pub(crate) fn ReplacedElementAlwaysClipsToContentBox(node: &FragmentPaintData) -> bool {
    node.ViewReplacedContent()
        .is_some_and(|replaced| !replaced.respects_css_overflow)
}

pub(crate) fn NeedsOverflowClipForReplacedContents(node: &FragmentPaintData) -> bool {
    let Some(replaced) = node.ViewReplacedContent() else {
        return false;
    };
    if replaced.is_svg_root {
        return replaced.clips_to_content_box;
    }
    // paint_property_tree_builder.cc NeedsOverflowClipForReplacedContents:
    // `replaced.StyleRef().HasBorderRadius()`.
    if node.Style().is_some_and(ComputedStyle::HasBorderRadius) {
        return true;
    }
    if replaced.is_image && !replaced.is_media {
        return false;
    }
    if replaced.is_layout_embedded_content && !replaced.is_embedded_object {
        return false;
    }
    true
}

// Source: paint_property_tree_builder.cc:2928-2952. The property builder
// checks LocalFrame::ClipsContent separately to keep scroll node geometry.
pub fn NeedsOverflowClip(node: &FragmentPaintData) -> bool {
    if !node.paint.HasSource() || !node.ViewEstablishesPaintState() {
        return false;
    }
    if let Some(replaced) = node.ViewReplacedContent() {
        if ReplacedElementAlwaysClipsToContentBox(node) || replaced.clips_to_content_box {
            return NeedsOverflowClipForReplacedContents(node);
        }
    }
    if node.paint.SourceKind() == NodeKind::kSvgViewportContainer {
        return node
            .GetLayoutObject()
            .and_then(LayoutObject::PaintSvgViewport)
            .is_some_and(|v| v.clip.is_some());
    }
    if !node.GetLayoutObject().is_some_and(LayoutObject::IsBox) {
        return false;
    }
    if node.GetLayoutObject().is_some_and(LayoutObject::IsOverscrollContainer) {
        return true;
    }
    node.GetLayoutObject().is_some_and(LayoutObject::ShouldClipOverflowAlongEitherAxis)
}

// Source: paint_property_tree_builder.cc:3015-3034. Border-shape has no
// boundary representation yet and is handled as unsupported rather than
// being inferred from border-radius geometry.
pub(crate) fn NeedsInnerBorderRadiusClip(node: &FragmentPaintData) -> bool {
    if node.ViewReplacedContent().is_some() && ReplacedElementAlwaysClipsToContentBox(node) {
        return false;
    }
    node.Style().is_some_and(ComputedStyle::HasBorderRadius)
        && node.GetLayoutObject().is_some_and(LayoutObject::IsBox)
        && NeedsOverflowClip(node)
        && node.GetLayoutObject().is_some_and(LayoutObject::ShouldClipOverflowAlongBothAxis)
}

pub fn ClipsOverflow(node: &FragmentPaintData) -> bool {
    NeedsOverflowClip(node)
}

pub(crate) fn ValidateFilters(filters: &[PaintFilterOperation]) {
    for filter in filters {
        if !filter.amount.is_finite()
            || !filter.offset.x.is_finite()
            || !filter.offset.y.is_finite()
            || !filter.blur_radius.is_finite()
            || filter.blur_radius < 0.0
            || !filter.color_matrix.iter().all(|value| value.is_finite())
        {
            panic!("filter geometry must be finite and nonnegative");
        }
        match filter.r#type {
            PaintFilterType::kBlur
            | PaintFilterType::kBrightness
            | PaintFilterType::kContrast
            | PaintFilterType::kSaturate => {
                if filter.amount < 0.0 {
                    panic!("filter amount must be nonnegative");
                }
            }
            PaintFilterType::kGrayscale
            | PaintFilterType::kInvert
            | PaintFilterType::kOpacity
            | PaintFilterType::kSepia => {
                if filter.amount < 0.0 || filter.amount > 1.0 {
                    panic!("filter amount must be in [0, 1]");
                }
            }
            PaintFilterType::kReference
            | PaintFilterType::kHueRotate
            | PaintFilterType::kLuminanceToAlpha
            | PaintFilterType::kColorMatrix
            | PaintFilterType::kConvolveMatrix
            | PaintFilterType::kComponentTransfer
            | PaintFilterType::kTurbulence
            | PaintFilterType::kDropShadow
            | PaintFilterType::kBoxReflect => {}
        }
    }
}
pub(crate) fn ResolveFilterImages(
    node: &PaintTreeNode<'_>,
    filters: &[PaintFilterOperation],
) -> Vec<PaintFilterOperation> {
    let fragment = node
        .fragment
        .as_deref()
        .expect("filter paint tree node has a fragment");
    let mut output = filters.to_vec();
    for filter in &mut output {
        if filter.r#type == PaintFilterType::kBoxReflect {
            // BoxReflectionUtils builds a fragment-local matrix from the
            // pixel-snapped stitched size. The first-fragment paint offset
            // affects rounding of the size, but is not part of the matrix.
            let reference = NinePieceImageGeometry::ReflectionReferenceRect(node);
            // The LOCAL paint offset (FragmentData::PaintOffset), whose
            // fraction the snapped size rounds with.
            let paint_offset = node.ExactLocalPaintOffset();
            let stitched_origin =
                fragment
                    .ViewStitchedDecoration()
                    .as_ref()
                    .map_or(paint_offset, |stitched| Offset {
                        x: paint_offset.x + stitched.fragment_origin.x
                            - stitched.fragment_offset.x,
                        y: paint_offset.y + stitched.fragment_origin.y
                            - stitched.fragment_offset.y,
                    });
            // PhysicalRect::PixelSnappedSize rounds LayoutUnit coordinates;
            // device scale belongs to the later compositor transform.
            let snap_size = |size: f64, origin: f64| {
                let result = (origin.fract() + size).round() - origin.fract().round();
                if result == 0.0 && size.abs() > 4.0 / 64.0 {
                    size.signum()
                } else {
                    result
                }
            };
            let snapped_width = snap_size(reference.width, stitched_origin.x);
            let snapped_height = snap_size(reference.height, stitched_origin.y);
            let (basis, edge) = match filter.reflection_direction {
                PaintReflectionDirection::kAbove => (snapped_height, 0.0),
                PaintReflectionDirection::kBelow => (snapped_height, 2.0 * snapped_height),
                PaintReflectionDirection::kLeft => (snapped_width, 0.0),
                PaintReflectionDirection::kRight => (snapped_width, 2.0 * snapped_width),
            };
            let gap = ResolveReflectionOffset(filter, basis);
            filter.reflection_offset = match filter.reflection_direction {
                PaintReflectionDirection::kAbove | PaintReflectionDirection::kLeft => edge - gap,
                PaintReflectionDirection::kBelow | PaintReflectionDirection::kRight => edge + gap,
            };
            filter.reflection_offset_percentage = 0.0;
            filter.reflection_offset_calculation = None;
            if let Some(image) = filter.reflection_mask_image.take() {
                filter.reflection_mask_layers =
                    NinePieceImageGeometry::ResolveReflectionMask(node, &image);
            }
            continue;
        }
        let Some(graph) = filter.reference_graph.as_mut() else {
            continue;
        };
        let graph = Arc::make_mut(graph);
        for primitive in &mut graph.primitives {
            let SvgFilterPrimitiveKind::kImage {
                resource_id,
                width,
                height,
                orientation,
                pixels,
                ..
            } = &mut primitive.kind
            else {
                continue;
            };
            let Some(id) = *resource_id else { continue };
            let Some(resources) = node.DocumentResources() else {
                graph
                    .unsupported
                    .get_or_insert("feImage bitmap has no PaintResources".into());
                continue;
            };
            let Some(image) = resources.images.iter().find(|image| image.id == id) else {
                graph
                    .unsupported
                    .get_or_insert("feImage bitmap resource is missing".into());
                continue;
            };
            if let Ok(bitmap) = image.AcquireBitmapPixels() {
                *width = image.width;
                *height = image.height;
                *orientation = image.orientation;
                *pixels = bitmap
            } else {
                graph.unsupported.get_or_insert(
                    "feImage document image recording is not raster-resolved".into(),
                );
            }
        }
    }
    // Keep masked reflection explicit. Raster consumes the resolved private
    // record layers; a pending mask stays an empty/transparent reflected
    // branch and can never become the visually much stronger unmasked form.
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thin_boxes_snap_their_size_at_the_device_scale() {
        let rect = PaintRect {
            x: -0.5,
            y: 34.5,
            width: 4.0 / 64.0,
            height: 0.5,
        };
        let snapped = PixelSnappedRect(&rect, 1.0);
        assert_eq!((snapped.x, snapped.y), (0.0, 35.0));
        assert_eq!((snapped.width, snapped.height), (0.0, 1.0));

        let rect = PaintRect {
            width: 5.0 / 64.0,
            height: 0.0,
            ..rect
        };
        let snapped = PixelSnappedRect(&rect, 1.0);
        assert_eq!((snapped.width, snapped.height), (1.0, 0.0));
        let snapped = PixelSnappedRect(&rect, 2.0);
        assert_eq!((snapped.width, snapped.height), (0.5, 0.0));
    }

    #[test]
    fn svg_root_transform_snaps_residual_and_scales_only_document_root() {
        let mut viewport = layout::result::SvgViewportGeometry::default();
        let size = Size { width: 100.0, height: 99.984375 };
        let offset = Offset { x: 0.0, y: 0.5 };
        let inline = TransformToPixelSnappedBorderBox(&viewport, size, offset, 1.0);
        assert_eq!(inline.values[12], 0.0);
        assert_eq!(inline.values[13], 1.0);
        assert_eq!(inline.values[0], 1.0);
        assert_eq!(inline.values[5], 1.0);

        viewport.is_document_element = true;
        let document = TransformToPixelSnappedBorderBox(&viewport, size, offset, 1.0);
        assert_eq!(document.values[12], 0.0);
        assert_eq!(document.values[13], 1.0);
        assert_eq!(document.values[0], 1.0);
        assert_eq!(document.values[5], 99.0 / 99.984375);
    }

    #[test]
    fn inline_svg_pixel_snap_adjustment_chooses_uniform_or_nonuniform_scale() {
        let viewport = layout::result::SvgViewportGeometry {
            inline_root_pixel_snapping_scale_adjustment: true,
            ..Default::default()
        };
        let snap = |width, height| {
            TransformToPixelSnappedBorderBox(
                &viewport, Size { width, height }, Offset::default(), 1.0,
            )
        };
        let uniform = snap(100.4, 99.8);
        assert_eq!(uniform.values[0], 100.0 / 100.4);
        assert_eq!(uniform.values[5], 100.0 / 100.4);

        let nonuniform = snap(1000.4, 10.4);
        assert_eq!(nonuniform.values[0], 1000.0 / 1000.4);
        assert_eq!(nonuniform.values[5], 10.0 / 10.4);
    }

    #[test]
    fn svg_root_transform_snaps_in_artifact_device_space() {
        let mut viewport = layout::result::SvgViewportGeometry::default();
        let mut size = Size { width: 100.0, height: 100.0 };
        let transform = TransformToPixelSnappedBorderBox(
            &viewport, size, Offset { x: 0.0, y: 1314.5 }, 2.0,
        );
        assert_eq!(transform.values[13], 1314.5);

        let property_space = TransformToPixelSnappedBorderBox(
            &viewport, size, Offset { x: 0.4, y: 0.4 }, 2.0,
        );
        assert_eq!(property_space.values[12], 0.5);
        assert_eq!(property_space.values[13], 0.5);

        size.width = 0.04;
        viewport.is_document_element = true;
        let tiny = TransformToPixelSnappedBorderBox(&viewport, size, Offset::default(), 2.0);
        assert_eq!(tiny.values[0] * size.width, 0.5);
    }
}
