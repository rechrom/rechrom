//! Chromium LayoutObject-to-fragment paint-property binding.
//!
//! This assembly-only owner keeps translated source types available while
//! assigning per-object binding and retained refresh self time to
//! `layout_fragment` in sampling profiles.

#![allow(non_snake_case)]

use crate::style_font::LayoutStyleFont as _;
use super::*;
use crate::fragment_data::FragmentData;

/// The style-derived slice of a fragment's PaintProperties that a paint-only
/// restyle replaces.
///
/// Source: core/layout/layout_object.cc:2970-3120 (LayoutObject::SetStyle /
/// StyleDidChange). Chromium installs the new ComputedStyle on the
/// LayoutObject; painters read it through StyleRef() and FragmentData keeps
/// its identity, geometry and border/padding facts. The retained-paint
/// refresh therefore rebinds only the effective style identity and the
/// stored background facts of a non-live style, instead of building and
/// discarding a complete PaintProperties binding for every restyled object.
pub(super) struct RetainedStyleBinding {
    pub(super) style: *const StyleComputedStyle,
    pub(super) live_style_facts: bool,
    pub(super) background_fill_layer_count: usize,
    pub(super) has_background: bool,
    pub(super) background_any_local_attachment_image: bool,
    pub(super) background_any_default_attachment_image: bool,
    pub(super) background_any_layer_uses_content_box: bool,
}

/// The ExportProperties(object, null, null) values of
/// RetainedStyleBinding, computed without the rest of the binding.
#[inline(never)]
pub(super) fn RetainedStyleBindingOf(object: *const LayoutObject) -> RetainedStyleBinding {
    let mut output = RetainedStyleBinding {
        style: std::ptr::null(),
        live_style_facts: false,
        background_fill_layer_count: 0,
        has_background: false,
        background_any_local_attachment_image: false,
        background_any_default_attachment_image: false,
        background_any_layer_uses_content_box: false,
    };
    if object.is_null() {
        return output;
    }
    let text_combine = DynamicTo::<LayoutTextCombine>(object);
    if !text_combine.is_null() {
        // TextCombinePainter paints decorations and emphasis from the parent
        // inline's style (core/paint/text_combine_painter.cc:35-48).
        let parent = unsafe { &*text_combine }.Parent();
        output.style = unsafe { &*parent }.StyleRef() as *const StyleComputedStyle;
    }
    if unsafe { &*object }.Attachment().is_none() {
        return output;
    }
    let style_resources = EffectiveStyleResources(object, std::ptr::null());
    let layout_style = unsafe { &*object }.StyleRef();
    output.style = layout_style as *const StyleComputedStyle;
    output.live_style_facts = foundation::IsManagedLayoutAddress(output.style);
    if !output.live_style_facts {
        output.background_fill_layer_count =
            layout_style_paint::style_paint_values::BackgroundFillLayerCount(layout_style);
        output.has_background = layout_style.HasBackground();
        let background_layers = layout_style.BackgroundLayers();
        output.background_any_local_attachment_image =
            background_layers.AnyLayerHasLocalAttachmentImage();
        output.background_any_default_attachment_image =
            background_layers.AnyLayerHasDefaultAttachmentImage();
        output.background_any_layer_uses_content_box =
            background_layers.AnyLayerUsesContentBox();
    }
    output
}

/// The StyleResourceData paired with `effective_style` for the attached
/// `object`: the object's own resources for its own style, and the
/// ::first-line resources of the object whose first-line style it is (the
/// fragment's object or the ancestor whose ::first-line it inherits), the
/// same pairing the Layout boundary's style index records.
fn EffectiveStyleResources<'a>(
    object: *const LayoutObject,
    effective_style: *const StyleComputedStyle,
) -> &'a crate::internal::layout_input::StyleResourceData {
    // SAFETY: the attachment lives as long as the LayoutObject this paint
    // export borrows.
    let resources_of = |candidate: &LayoutObject| -> &'a crate::internal::layout_input::StyleResourceData {
        unsafe {
            &*(candidate
                .AttachedStyleResources()
                .expect("attached object has resource bindings")
                as *const crate::internal::layout_input::StyleResourceData)
        }
    };
    let own = resources_of(unsafe { &*object });
    if effective_style.is_null() {
        return own;
    }
    let mut current = object;
    while let Some(candidate) = unsafe { current.as_ref() } {
        if candidate.Attachment().is_some() {
            if std::ptr::eq(candidate.AttachedFirstLineStyle(), effective_style) {
                return candidate
                    .AttachedFirstLineStyleResources()
                    .map(|resources| unsafe {
                        &*(resources.as_ref() as *const crate::internal::layout_input::StyleResourceData)
                    })
                    .unwrap_or_else(|| resources_of(candidate));
            }
            if std::ptr::eq(candidate.StyleRef() as *const StyleComputedStyle, effective_style) {
                return resources_of(candidate);
            }
        }
        current = candidate.Parent() as *const LayoutObject;
    }
    own
}

/// The document-resolved style resources (SVG paint servers, ...) paired
/// with `effective_style` for `object`, borrowed for one paint. None for an
/// object without a source Node.
pub(crate) fn LiveStyleResources(
    object: &LayoutObject,
    effective_style: *const StyleComputedStyle,
) -> Option<&crate::internal::layout_input::StyleResourceData> {
    object.AttachedStyleResources()?;
    Some(EffectiveStyleResources(object, effective_style))
}

// Source: core/paint/paint_property_tree_builder.cc:464-470. Compositor
// element ids belong to the active FragmentData, not to its LayoutObject's
// first fragment. This distinction is observable for fragmented boxes: each
// FragmentData owns a different UniqueObjectId while all fragments share the
// same LayoutObject.
pub(crate) fn PropertyFragmentUniqueId(
    object: *const LayoutObject,
    fragment_data: *mut FragmentData,
) -> u64 {
    let fragment_data = if fragment_data.is_null() {
        unsafe { &mut *object.cast_mut() }
            .GetMutableForPainting()
            .FirstFragment() as *mut FragmentData
    } else {
        fragment_data
    };
    let fragment_data = unsafe { &mut *fragment_data };
    if !fragment_data.HasUniqueId() {
        // A retained handle may first bind a sidecar after the layout pass.
        // Only the first access can allocate its GC-owned FragmentDataRareData.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        fragment_data.EnsureId();
    }
    fragment_data.UniqueId()
}

pub(crate) fn ExportPrePaintInvalidation(
    object: *const LayoutObject,
) -> crate::fragment_tree::PrePaintInvalidation {
    if object.is_null() {
        return Default::default();
    }
    let object = unsafe { &*object };
    use crate::internal::pre_paint_subtree_walk_reasons::PrePaintSubtreeWalkReason as Reason;
    let own = object.GetPrePaintSubtreeWalkReasons();
    let descendants = object.GetDescendantPrePaintSubtreeWalkReasons();
    crate::fragment_tree::PrePaintInvalidation {
        effective_allowed_touch_action_changed: own.contains(Reason::kEffectiveAllowedTouchAction),
        descendant_effective_allowed_touch_action_changed: descendants.contains(Reason::kEffectiveAllowedTouchAction),
        blocking_wheel_event_handler_changed: own.contains(Reason::kBlockingWheelEventHandler),
        descendant_blocking_wheel_event_handler_changed: descendants.contains(Reason::kBlockingWheelEventHandler),
        needs_paint_property_update: object.NeedsPaintPropertyUpdate(),
        descendant_needs_paint_property_update: object.DescendantNeedsPaintPropertyUpdate(),
        child_pre_paint_blocked_by_display_lock: object.ChildPrePaintBlockedByDisplayLock(),
        should_check_for_paint_invalidation: object.ShouldCheckForPaintInvalidation(),
        background_needs_full_paint_invalidation: object.BackgroundNeedsFullPaintInvalidation(),
        full_paint_invalidation_reason: object
            .ShouldDoFullPaintInvalidation()
            .then(|| object.PaintInvalidationReasonForPrePaint()),
        should_check_layout_for_paint_invalidation: object.ShouldCheckLayoutForPaintInvalidation(),
        descendant_should_check_layout_for_paint_invalidation: object
            .DescendantShouldCheckLayoutForPaintInvalidation(),
        subtree_should_check_for_paint_invalidation: object
            .SubtreeShouldCheckForPaintInvalidation(),
        subtree_should_do_full_paint_invalidation: object.SubtreeShouldDoFullPaintInvalidation(),
        should_delay_full_paint_invalidation: object.ShouldDelayFullPaintInvalidation(),
        previous_visibility_visible: object.PreviousVisibilityVisible(),
        visual_rect_respects_visibility: object.VisualRectRespectsVisibility(),
        should_invalidate_selection: object.ShouldInvalidateSelection(),
        can_be_selection_leaf: object.CanBeSelectionLeaf(),
    }
}

/// The decorating ancestor's live ComputedStyle and the ancestor itself
/// (whose SVGResources supply the paint servers), borrowed from the
/// LayoutObject tree for the paint walk.
/// Source: core/paint/text_painter.cc:743-764
/// (SvgTextPaintState::TextDecorationObject) and :766-787 (the decorating
/// object's style, or its ::first-line style, supplies fill and stroke).
pub(crate) fn LiveSvgTextDecorationSource<'a>(
    object: &'a LayoutObject,
    effective_style: &StyleComputedStyle,
) -> Option<(&'a StyleComputedStyle, &'a LayoutObject)> {
    if !object.IsSVGInlineText() {
        return None;
    }
    let use_first_line = !std::ptr::eq(effective_style, object.StyleRef());
    let mut result = object.Parent();
    while !result.is_null() {
        let ancestor: &'a LayoutObject = unsafe { &*result };
        let style = if use_first_line {
            ancestor.FirstLineStyleRef()
        } else {
            ancestor.StyleRef()
        };
        if style.GetTextDecorationLine() != TextDecorationLine::kNone {
            ancestor.AttachedStyleResources()?;
            return Some((style, ancestor));
        }
        result = ancestor.Parent();
    }
    None
}

#[inline(never)]
pub(super) fn ExportProperties(
    object: *const LayoutObject,
    fragment_data: *mut FragmentData,
    effective_style: *const StyleComputedStyle,
    variant: crate::internal::style_variant::StyleVariant,
) -> PaintProperties {
    let mut output = PaintProperties::default();
    if object.is_null() {
        return output;
    }
    output.BindSourceObject(object);
    // PaintInvalidator's readiness step (paint_invalidator.cc:222) runs
    // in the caller that snapshots the invalidation facts.
    output.property_fragment_unique_id = PropertyFragmentUniqueId(object, fragment_data);
    // DisplayItemClient::DebugName() is read from the bound source object
    // on demand (PaintProperties::DisplayItemClientDebugName).
    let text_combine = DynamicTo::<LayoutTextCombine>(object);
    if !text_combine.is_null() {
        let text_combine = unsafe { &*text_combine };
        // TextCombinePainter paints decorations and emphasis from the parent
        // inline's style after restoring the compressed-text transform. The
        // anonymous LayoutTextCombine has no source Node; its fragment reads
        // the parent's live style.
        // cpp: core/paint/text_combine_painter.cc:35-48
        let parent = text_combine.Parent();
        let parent_style = unsafe { &*parent }.StyleRef();
        output.BindStyleVariant(None);
        output.BindSourceStyle(parent_style);
        output.writing_mode = PublicWritingMode(parent_style.GetWritingMode());
    }
    let layout_box = DynamicTo::<LayoutBox>(object);
    // Only objects with a Node carry source paint inputs.
    if unsafe { &*object }.Attachment().is_none() {
        return output;
    }
    let style_resources = EffectiveStyleResources(object, effective_style);
    output.logical_tree_order = unsafe { &*object }.LogicalTreeOrder();
    let layout_style = if effective_style.is_null() {
        unsafe { &*object }.StyleRef()
    } else {
        unsafe { &*effective_style }
    };
    let style_facts = crate::style_projection::ReadFragmentStyleFacts(layout_style);
    // The fragment records only its effective ComputedStyle's identity
    // (PhysicalFragment::Style()); painters, PrePaint and hit testing read
    // that owner in place, and the document resources paired with it
    // (FragmentPaintData::DocumentStyleResources, ClipPath, FilterOperations,
    // MaskLayers) when they need them. Chromium likewise resolves the
    // ::selection painting style and the SVG decorating-ancestor style
    // (text_painter.cc:743-787) while painting.
    output.BindStyleVariant(Some(variant));
    output.BindSourceStyle(layout_style);
    output.border = style_facts.border;
    output.padding = style_facts.padding;
    // Chromium's PrePaint and painters read these from the LayoutObject's
    // ComputedStyle and LayoutBox (e.g. paint_property_tree_builder.cc
    // UpdateOverflowClip/UpdateScrollAndScrollTranslation, box_painter_base.cc
    // PaintFillLayers). PaintProperties reads them through the source style
    // when it is this live ComputedStyle and stores copies only otherwise.
    let live_style_facts = output
        .SourceStyle()
        .is_some_and(|style| std::ptr::eq(style, layout_style));
    output.BindLiveStyleFacts(live_style_facts);
    if !live_style_facts {
        output.effective_zoom = layout_style.EffectiveZoom();
        output.background_fill_layer_count =
            layout_style_paint::style_paint_values::BackgroundFillLayerCount(
                layout_style,
            );
        output.has_background = layout_style.HasBackground();
        let background_layers = layout_style.BackgroundLayers();
        output.background_any_local_attachment_image =
            background_layers.AnyLayerHasLocalAttachmentImage();
        output.background_any_default_attachment_image =
            background_layers.AnyLayerHasDefaultAttachmentImage();
        output.background_any_layer_uses_content_box =
            background_layers.AnyLayerUsesContentBox();
        output.margin = style_facts.margin;
        output.border_styles = style_facts.border_styles;
        output.display = style_facts.display;
        output.position = style_facts.position;
        output.fixed_to_view =
            !layout_box.is_null() && unsafe { &*layout_box }.IsFixedToView(std::ptr::null());
        output.needs_anchor_position_scroll_adjustment = !layout_box.is_null()
            && unsafe { &*layout_box }.NeedsAnchorPositionScrollAdjustment();
        // PhysicalFragment::IsFloating is the LayoutObject's floating bit
        // (LayoutBox::ShouldBeHandledAsFloating): a flex or grid item's
        // `float` is ignored.
        output.floating = if unsafe { &*object }.IsFloating() {
            style_facts.floating
        } else {
            crate::internal::layout_input::FloatSide::kNone
        };
        output.writing_mode = style_facts.writing_mode;
        output.direction = style_facts.direction;
        output.overflow_x = style_facts.overflow_x;
        output.overflow_y = style_facts.overflow_y;
        output.overscroll_behavior_x =
            crate::internal::boundary::layout_boundary::LiveOverscrollBehavior(
                layout_style.OverscrollBehaviorX(),
            );
        output.overscroll_behavior_y =
            crate::internal::boundary::layout_boundary::LiveOverscrollBehavior(
                layout_style.OverscrollBehaviorY(),
            );
        // Source: core/paint/paint_property_tree_builder.cc:3634-3635.
        output.prevent_scroll_axis_locking =
            layout_style.ScrollAxisLock() == style_values::EScrollAxisLock::kNone;
    }
    // SVG shape, transform, viewport and viewBox are read live from the
    // LayoutSVG owners (PaintProperties::SvgShape / SvgViewport / ...).
    output
}

/// The viewport of a live LayoutSVGResourceContainer (SVGLengthContext of
/// its element), read from the container itself.
fn ResourceContainerViewport(resource: &LayoutObject) -> Option<Size> {
    let size = resource.SvgLayout()?.ViewportSize(resource);
    Some(Size {
        width: f64::from(size.width()),
        height: f64::from(size.height()),
    })
}

/// The client's `clip-path: url()` operation (ComputedStyle::ClipPath() as
/// a ReferenceClipPathOperation), borrowed from the live style.
fn ReferenceClipPathOf(
    style: &StyleComputedStyle,
) -> Option<&layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation> {
    use layout_style::style::clip_path_operation::{ClipPathOperation, OperationType};
    let operation = unsafe { style.ClipPath()?.as_ref() }?;
    (operation.GetType() == OperationType::kReference).then(|| unsafe {
        &*(operation as *const dyn ClipPathOperation
            as *const layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation)
    })
}

/// The local mask source image of `style`'s mask FillLayers whose fragment
/// and TreeScope are `id` / `scope` (the ImageResourceObserver client of
/// one mask layer, StyleMaskSourceImage::GetSVGResource).
fn LocalMaskSourceOf<'a>(
    style: &'a StyleComputedStyle,
    id: &str,
    scope: layout_style::style::reference_clip_path_operation::SvgClipResourceScope,
) -> Option<&'a layout_style::style::style_mask_source_image::StyleMaskSourceImage> {
    let mut layer = style.MaskLayers() as *const layout_style::style::fill_layer::FillLayer;
    while let Some(current) = unsafe { layer.as_ref() } {
        let local = unsafe { current.GetImage().as_ref() }
            .and_then(layout_style::style::style_mask_source_image::MaskSourceImage)
            .filter(|mask| mask.IsLocal());
        if let Some(mask) = local {
            if mask.ResourceScope() == Some(scope) && mask.NormalizedFragment() == id {
                return Some(mask);
            }
        }
        layer = current.Next();
    }
    None
}

/// The `filter: url()` operation of `operations` whose URL is `url`.
fn ReferenceFilterOf<'a>(
    operations: &'a layout_style::style::filter_operations::FilterOperations,
    url: &str,
) -> Option<&'a layout_style::style::filter_operation::ReferenceFilterOperation> {
    use layout_style::style::filter_operation::{OperationType, ReferenceFilterOperation};
    operations.Operations().iter().find_map(|member| {
        let operation = unsafe { member.Get().as_ref() }?;
        if operation.GetType() != OperationType::kReference {
            return None;
        }
        let reference = unsafe { &*(operation as *const _ as *const ReferenceFilterOperation) };
        (reference.Url().Utf8() == url).then_some(reference)
    })
}

/// ClipPathClipper's resource lookup for `object`'s `clip-path` value
/// (core/paint/clip_path_clipper.cc, ClipPathClipper::PathBasedClipInternal
/// and LayoutSVGResourceClipper): a local `url()` binds the clipPath content
/// and its resource viewport. A missing or wrong-kind resource supplies no
/// clip; a present, empty graph remains a real empty clip. An external IRI
/// is an ExternalSVGResource whose document is not loaded: no clipper.
///
/// The live LayoutSVGResourceClipper (GetSVGResourceAsType through the
/// installed ISvgResources) is read and its content shared by `Arc`.
pub(crate) fn BindClipPathResource(
    object: &LayoutObject,
    style: &StyleComputedStyle,
    mut clip: crate::internal::paint_input::ClipPathPaint,
    reference_box: gfx::RectF,
) -> Option<crate::internal::paint_input::ClipPathPaint> {
    if clip.reference_url.is_none() {
        return Some(clip);
    }
    // The SVGResource kind (local, or an unloaded ExternalSVGResource with
    // no target) is decided by the resource lookup behind the hooks
    // (ElementStyleResources::GetSVGResourceFromValue); an absent clipper
    // is no clip, as GetSVGResourceAsType returning null.
    BindLiveClipPathResource(object, style, &mut clip, reference_box)?.then_some(clip)
}

/// The live clipper lookup of BindClipPathResource: None when the clipper is
/// absent or has no content (no clip, as GetSVGResourceAsType returning
/// null); Some(false) when the bound resource has no viewport (no clip).
fn BindLiveClipPathResource(
    object: &LayoutObject,
    style: &StyleComputedStyle,
    clip: &mut crate::internal::paint_input::ClipPathPaint,
    reference_box: gfx::RectF,
) -> Option<bool> {
    let hooks = object.SvgLayout()?;
    let reference = ReferenceClipPathOf(style)?;
    let graph = hooks.ClipPathContent(object, reference, reference_box)?;
    let resource = unsafe { hooks.ClipPathResource(object, reference).as_ref() }?;
    clip.reference_target_id = resource.SourceId();
    clip.reference_error = graph.unsupported.clone();
    clip.reference_graph = Some(graph);
    let Some(viewport) = ResourceContainerViewport(resource) else {
        return Some(false);
    };
    clip.reference_viewport = Some(viewport);
    Some(true)
}

/// SVGMaskPainter's resource lookup for `style`'s local `url()` mask layers
/// (core/paint/svg_mask_painter.cc, LayoutSVGResourceMasker): each binds the
/// mask content, its resource viewport and, for `match-source`, the mask's
/// mask-type. A reference without a bound resource is an invalid mask image.
///
/// Each reference reads the live LayoutSVGResourceMasker (the layer's
/// ImageResourceObserver client, StyleMaskSourceImage::GetSVGResource).
pub(crate) fn BindMaskResources(
    object: &LayoutObject,
    style: &StyleComputedStyle,
    layers: &mut [crate::internal::paint_input::PaintMaskLayer],
    reference_box: gfx::RectF,
) {
    let hooks = object.SvgLayout();
    let mut bindings = layout_style_paint::style_paint_values::MaskReferences(style);
    if let Some(hooks) = hooks {
        for reference in &mut bindings {
            BindLiveMaskReference(object, style, hooks, reference, reference_box);
        }
    }
    for layer in layers {
        let Some(reference) = layer.svg_reference.as_mut() else {
            continue;
        };
        let Some(binding) = bindings
            .iter()
            .find(|binding| binding.id == reference.id && binding.scope == reference.scope)
        else {
            layer.image_state = crate::internal::paint_input::PaintMaskImageState::kInvalid;
            continue;
        };
        *reference = binding.clone();
        if let Some(graph) = reference.graph.as_ref() {
            layer.source_error = graph.unsupported.clone();
            if layer.match_source {
                layer.mode = graph.mode;
            }
        } else {
            layer.image_state = crate::internal::paint_input::PaintMaskImageState::kInvalid;
        }
    }
}

/// BindMaskResources for one reference; false when the masker is absent or
/// has no content (the reference stays unbound: an invalid mask image).
fn BindLiveMaskReference(
    object: &LayoutObject,
    style: &StyleComputedStyle,
    hooks: &dyn crate::internal::svg_resource_hooks::ISvgResources,
    reference: &mut crate::internal::paint_input::SvgMaskReference,
    reference_box: gfx::RectF,
) -> bool {
    let Some(mask) = LocalMaskSourceOf(style, &reference.id, reference.scope) else {
        return false;
    };
    let Some(graph) = hooks.MaskContent(object, mask, reference_box) else {
        return false;
    };
    let Some(resource) = (unsafe { hooks.MaskResource(object, mask).as_ref() }) else {
        return false;
    };
    reference.target_id = resource.SourceId();
    match ResourceContainerViewport(resource) {
        Some(viewport) => {
            reference.graph = Some(graph);
            reference.viewport = Some(viewport);
        }
        None => reference.graph = None,
    }
    true
}

/// SVGFilterBuilder's resource lookup for each local `url()` reference in
/// `filters` (core/paint/filter_effect_builder.cc,
/// LayoutSVGResourceFilter): binds the filter data, whose FillPaint /
/// StrokePaint inputs are the referencing style's fill and stroke.
/// `operations` is the style's FilterOperations the values were converted
/// from (`Filter()` or `BackdropFilter()`).
///
/// The live LayoutSVGResourceFilter's per-client data
/// (SVGElementResourceClient::UpdateFilterData) is shared by `Arc`. A
/// reference without a live filter stays unbound.
pub(crate) fn BindFilterResources(
    object: Option<&LayoutObject>,
    style: &StyleComputedStyle,
    operations: &layout_style::style::filter_operations::FilterOperations,
    filters: &mut [crate::internal::paint_input::PaintFilterOperation],
    reference_box: gfx::RectF,
) {
    let hooks = object.and_then(|o| o.SvgLayout());
    let mut client_paints = None;
    let mut references = 0usize;
    let mut bound = 0usize;
    for filter in filters {
        if filter.r#type != crate::internal::paint_input::PaintFilterType::kReference {
            continue;
        }
        references += 1;
        let Some(url) = filter.reference_url.as_deref() else {
            continue;
        };
        let live_data = match (object, hooks) {
            (Some(object), Some(hooks)) => ReferenceFilterOf(operations, url)
                .and_then(|reference| hooks.FilterData(object, reference, reference_box)),
            _ => None,
        };
        if let Some(graph) = live_data {
            let (fill, stroke) = client_paints
                .get_or_insert_with(|| {
                    (
                        layout_style_paint::style_paint_values::SvgFill(style),
                        layout_style_paint::style_paint_values::SvgStroke(style),
                    )
                })
                .clone();
            // The client's data carries the client's FillPaint /
            // StrokePaint; data that does not yet gets them applied here.
            let graph = if graph.fill_paint == fill && graph.stroke_paint == stroke {
                graph
            } else {
                let mut graph = (*graph).clone();
                graph.fill_paint = fill;
                graph.stroke_paint = stroke;
                Arc::new(graph)
            };
            filter.reference_error = graph.unsupported.clone();
            filter.reference_graph = Some(graph);
            bound += 1;
        }
    }
    if browser_tracing::enabled() && references != 0 {
        browser_tracing::instant(
            "layout_fragment",
            "BindFilterResources",
            &[
                ("references", references as f64),
                ("bound", bound as f64),
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_fragment_unique_id_uses_selected_fragment_data() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut first = FragmentData::default();
        let mut second = FragmentData::default();
        let first_id = PropertyFragmentUniqueId(std::ptr::null(), &mut first);
        let second_id = PropertyFragmentUniqueId(std::ptr::null(), &mut second);

        assert_ne!(first_id, second_id);
        assert_eq!(
            first_id,
            PropertyFragmentUniqueId(std::ptr::null(), &mut first)
        );
        assert_eq!(
            second_id,
            PropertyFragmentUniqueId(std::ptr::null(), &mut second)
        );
    }
}

/// Selection commit updates the same resident PrePaint sidecars after LayoutClean.
/// This is also the live projection behind
/// `PaintProperties::LivePrePaintInvalidation`.
pub(crate) fn ExportSelectionPrePaintInvalidation(
    object: *const LayoutObject,
) -> crate::fragment_tree::PrePaintInvalidation {
    ExportPrePaintInvalidation(object)
}

// Live LayoutObject / PaintLayer / Element paint facts read by the
// PaintProperties getters (stage 2 of the Layout -> Paint export removal).
// Chromium's PrePaint and painters query these on the LayoutObject itself.

/// Source: core/paint/css_mask_painter.cc:44-98 and
/// svg_background_paint_context.cc:29-33. Ordinary CSS boxes, including
/// SVGForeignObject, use one object-wide maximum mask region for
/// ObjectPaintProperties::MaskClip. The no-clip query unions the
/// foreignObject's self-painting descendants at its PaintLayer.
pub(crate) fn LiveCssMaskBoundingBox(object: &LayoutObject) -> Option<FragmentPaintRect> {
    let object_ptr = object as *const LayoutObject as *mut LayoutObject;
    let style = object.StyleRef();
    if !(style.HasMask()
        && object.IsBoxModelObject()
        && (!object.IsSVGChild() || object.IsSVGForeignObject()))
    {
        return None;
    }
    let no_clip = style.MaskLayers().LayersClipMax() == EFillBox::kNoClip;
    let mut bounds = if object.IsBox() {
        let box_ = unsafe { &*To::<LayoutBox>(object_ptr) };
        if no_clip {
            let layer = box_.Layer();
            assert!(!layer.is_null());
            unsafe { &*layer }.LocalBoundingBoxIncludingSelfPaintingDescendants()
        } else {
            box_.PhysicalBorderBoxRect()
        }
    } else {
        let inline = unsafe { &*To::<LayoutInline>(object_ptr) };
        if no_clip {
            let layer = inline.Layer();
            assert!(!layer.is_null());
            unsafe { &*layer }.LocalBoundingBoxIncludingSelfPaintingDescendants()
        } else {
            inline.PhysicalLinesBoundingBox()
        }
    };
    if style.HasMaskBoxImageOutsets() {
        bounds.Expand(&style.MaskBoxImageOutsets());
    }
    Some(ExportInkRect(bounds))
}

/// LayoutBox::ScrollableOverflowRect(); None for objects that are not boxes.
pub(crate) fn LiveScrollableOverflow(object: &LayoutObject) -> Option<FragmentPaintRect> {
    let layout_box = DynamicTo::<LayoutBox>(object as *const LayoutObject);
    unsafe { layout_box.as_ref() }.map(|box_| ExportInkRect(box_.ScrollableOverflowRect()))
}

/// Source: core/paint/paint_layer_painter.cc:192-219
/// (PaintLayerPainter::FirstFragmentVisualRect). The LayoutObject-local
/// filtered overflow; PaintLayerPainter applies the FragmentData paint offset.
pub(crate) fn LivePaintLayerFirstFragmentVisualRect(layer: &crate::internal::paint_layer::PaintLayer) -> FragmentPaintRect {
    let layout_object = layer.GetLayoutObject();
    let mut visual_rect = if layout_object.IsBox() {
        let layout_box = DynamicTo::<LayoutBox>(layout_object);
        debug_assert!(!layout_box.is_null());
        unsafe { &*layout_box }.SelfVisualOverflowRect()
    } else {
        layout_object.VisualOverflowRect()
    };
    visual_rect = layout_object.ApplyFiltersToRect(&visual_rect);
    let visual_rect = gfx::ToEnclosingRect(gfx::RectF::from(visual_rect));
    FragmentPaintRect {
        offset: Offset {
            x: visual_rect.x() as f64,
            y: visual_rect.y() as f64,
        },
        size: Size {
            width: visual_rect.width() as f64,
            height: visual_rect.height() as f64,
        },
    }
}

/// Source: core/paint/paint_layer_painter.cc:304-318 — the layer box's
/// ContentsVisualOverflowRect(); None when the layer object is not a box.
pub(crate) fn LivePaintLayerContentsVisualRect(layer: &crate::internal::paint_layer::PaintLayer) -> Option<FragmentPaintRect> {
    let layout_box = DynamicTo::<LayoutBox>(layer.GetLayoutObject());
    unsafe { layout_box.as_ref() }.map(|box_| ExportInkRect(box_.ContentsVisualOverflowRect()))
}

/// Source: core/paint/paint_layer.cc:2044-2047 (PaintLayer::FilterReferenceBox).
pub(crate) fn LivePaintLayerFilterReferenceBox(layer: &crate::internal::paint_layer::PaintLayer) -> Option<FragmentPaintRect> {
    layer
        .HasFilterThatMovesPixels()
        .then(|| ExportInkRect(layer.LocalBoundingBoxIncludingSelfPaintingDescendants()))
}

/// Source: core/paint/paint_layer.cc (PaintLayer::FilterViewport).
pub(crate) fn LivePaintLayerFilterViewport(layer: &crate::internal::paint_layer::PaintLayer) -> Option<Size> {
    if !layer.HasFilterThatMovesPixels() {
        return None;
    }
    layer.ComputeFilterViewport().map(|viewport| Size {
        width: f64::from(viewport.width()),
        height: f64::from(viewport.height()),
    })
}

/// LayoutReplaced::GetSelectionState (layout_replaced.cc:599-617).
pub(crate) fn LiveReplacedSelectionState(object: &LayoutObject) -> crate::internal::selection_state::SelectionState {
    let replaced = DynamicTo::<crate::internal::layout_replaced::LayoutReplaced>(
        object as *const LayoutObject,
    );
    unsafe { replaced.as_ref() }.map_or(crate::internal::selection_state::SelectionState::kNone, |replaced| {
        replaced.GetSelectionState()
    })
}

/// LayoutReplaced::LocalSelectionVisualRect (layout_replaced.cc:599-617).
pub(crate) fn LiveReplacedLocalSelectionVisualRect(
    object: &LayoutObject,
) -> Option<FragmentPaintRect> {
    let replaced = DynamicTo::<crate::internal::layout_replaced::LayoutReplaced>(
        object as *const LayoutObject,
    );
    let rect = unsafe { replaced.as_ref() }?.LocalSelectionVisualRect();
    (!rect.IsEmpty()).then(|| ExportInkRect(rect))
}

/// `DynamicTo<Element>(GetNode)` over the real DOM node.
fn LiveElement(object: &LayoutObject) -> Option<dom_node::LiveNode<'_>> {
    object.GetNode().filter(|node| node.IsElementNode())
}

/// Element::GetRegionCaptureCropId(), read as PaintController's
/// region-capture chunk metadata does (box_fragment_painter.cc).
pub(crate) fn LiveRegionCaptureCropId(object: &LayoutObject) -> Option<[u64; 2]> {
    LiveElement(object).and_then(|element| element.RegionCaptureCropId())
}

/// Element tracked sub-rects, read as PaintController's tracked-element
/// chunk metadata does.
pub(crate) fn LiveTrackedElementSubRects(
    object: &LayoutObject,
) -> &[crate::internal::layout_input::TrackedElementSubRect] {
    LiveElement(object).map_or(&[], |element| element.Data().TrackedElementSubRects())
}

// DOM-sourced facts. Chromium's painters read them from the LayoutObject's
// Node / Element (e.g. ImagePainter's HTMLImageElement decoding mode,
// VideoPainter's HTMLVideoElement frame). `None` means the object has no
// source Node; ExportProperties exported no such facts for it either.

/// Whether the object stands for a source node the LayoutTreeBuilder
/// attached (non-anonymous objects, including generated content).
fn LiveSourceNode(object: &LayoutObject) -> Option<()> {
    object.Attachment().map(|_| ())
}

/// The object's real element, read under the Document lease: Some(None)
/// for a source object that is not an element (text, generated content).
fn LiveSourceElement(object: &LayoutObject) -> Option<Option<dom_node::LiveNode<'_>>> {
    LiveSourceNode(object)?;
    Some(object.GetNode().filter(|node| node.IsElementNode()))
}

/// HTMLFormControlElement::FormControlType
/// (core/html/forms/html_form_control_element.h) of a real element.
fn LiveFormControlType(
    node: dom_node::LiveNode<'_>,
) -> Option<crate::internal::form_control_types::FormControlType> {
    use crate::internal::form_control_types::FormControlType as T;
    use dom_node::DOMInputType as I;
    if !node.IsAnyHTMLElement() {
        return None;
    }
    match node.LocalName() {
        "textarea" => Some(T::kTextArea),
        "select" => Some(if node.FastHasAttribute("multiple") {
            T::kSelectMultiple
        } else {
            T::kSelectOne
        }),
        "button" => Some(
            match node
                .FastGetAttribute("type")
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("reset") => T::kButtonReset,
                Some("button") => T::kButtonButton,
                _ => T::kButtonSubmit,
            },
        ),
        "input" => node.InputType().map(|input_type| match input_type {
            I::kButton => T::kInputButton,
            I::kColor => T::kInputColor,
            I::kFile => T::kInputFile,
            I::kHidden => T::kInputHidden,
            I::kImage => T::kInputImage,
            I::kNumber => T::kInputNumber,
            I::kRange => T::kInputRange,
            I::kReset => T::kInputReset,
            I::kSubmit => T::kInputSubmit,
            I::kRadio => T::kInputRadio,
            I::kCheckbox => T::kInputCheckbox,
            I::kDate => T::kInputDate,
            I::kDateTimeLocal => T::kInputDatetimeLocal,
            I::kMonth => T::kInputMonth,
            I::kTime => T::kInputTime,
            I::kWeek => T::kInputWeek,
            I::kEmail => T::kInputEmail,
            I::kPassword => T::kInputPassword,
            I::kSearch => T::kInputSearch,
            I::kTelephone => T::kInputTelephone,
            I::kURL => T::kInputUrl,
            I::kText => T::kInputText,
        }),
        _ => None,
    }
}

/// HTMLFormControlElement::IsDisabledFormControl
/// (core/html/forms/html_form_control_element.cc): the element's own
/// `disabled`, or a disabled fieldset ancestor unless the element is inside
/// that fieldset's first legend.
fn LiveIsDisabledFormControl(node: dom_node::LiveNode<'_>) -> bool {
    if node.FastHasAttribute("disabled") {
        return true;
    }
    let mut ancestor = node.parentNode();
    while let Some(fieldset) = ancestor {
        if fieldset.IsHTMLElement("fieldset") && fieldset.FastHasAttribute("disabled") {
            let mut legend = fieldset.firstChild();
            while let Some(child) = legend {
                if child.IsHTMLElement("legend") {
                    break;
                }
                legend = child.nextSibling();
            }
            let mut current = Some(node);
            let mut inside_first_legend = false;
            while let Some(candidate) = current {
                if legend.is_some_and(|legend| legend.Index() == candidate.Index()) {
                    inside_first_legend = true;
                    break;
                }
                if candidate.Index() == fieldset.Index() {
                    break;
                }
                current = candidate.parentNode();
            }
            if !inside_first_legend {
                return true;
            }
        }
        ancestor = fieldset.parentNode();
    }
    false
}

/// The source classification fixed on the LayoutObject at creation
/// (`LayoutObject::SourceKind`); None for an anonymous object.
pub(crate) fn LiveSourceKind(object: &LayoutObject) -> Option<NodeKind> {
    object.SourceKind()
}

/// ImageElementBase::GetDecodingModeForPainting: the `decoding` attribute
/// of an image element (HTMLImageElement, or an image-type input) as
/// ImageElementBase::setDecodingMode parses it; invalid or missing values
/// keep the unspecified preference.
pub(crate) fn LiveImageDecodingMode(
    object: &LayoutObject,
) -> Option<image_resource::ImageDecodingMode> {
    let node = object.GetNode()?;
    let is_image_element = node.IsHTMLImageElement()
        || (node.IsHTMLElement("input")
            && node.InputType() == Some(dom_node::persistent_document::DOMInputType::kImage));
    if !is_image_element {
        return Some(image_resource::ImageDecodingMode::default());
    }
    Some(
        match node
            .FastGetAttribute("decoding")
            .map(|value| value.to_ascii_lowercase())
            .as_deref()
        {
            Some("sync") => image_resource::ImageDecodingMode::kSync,
            Some("async") => image_resource::ImageDecodingMode::kAsync,
            _ => image_resource::ImageDecodingMode::kUnspecified,
        },
    )
}

/// The current frame VideoPainter paints for an HTMLVideoElement.
pub(crate) fn LiveVideoFrameResourceId(
    object: &LayoutObject,
) -> Option<Option<image_resource::ImageId>> {
    let node = object.GetNode()?;
    Some(
        node.IsVideoElement()
            .then(|| node.GetDocument().VideoFrameMetadataFor(node.Id()))
            .flatten()
            .map(|frame| frame.resource_id),
    )
}

/// The focused HTMLAreaElement ImagePainter outlines on this image
/// (ImagePainter::PaintAreaElementFocusRing, core/paint/image_painter.cc):
/// the document's focused element when it is an area of this image's map
/// with a potential path, with its geometry and outline style.
pub(crate) fn LiveFocusedImageMapArea(
    object: &LayoutObject,
) -> Option<Option<crate::internal::layout_input::FocusedImageMapArea>> {
    let Some(image) = LiveSourceElement(object)? else {
        return Some(None);
    };
    let document = image.GetDocument();
    Some(document.FocusedUserActionElements().find_map(|area| {
        let area_node = document.LiveNodeAt(area);
        let area_id = area_node.Id();
        if !document.ImageMapAreaHasPotentialPath(area_id)
            || document.ImageMapImageForAreaId(area_id) != Some(image.Id())
        {
            return None;
        }
        let source = area_node.GetComputedStyle()?;
        let (shape, coordinates) = document.ImageMapAreaGeometry(area)?;
        Some(crate::internal::layout_input::FocusedImageMapArea {
            shape,
            coordinates: coordinates.to_vec(),
            has_outline: source.HasOutline(),
            outline_style_is_auto: source.OutlineStyleIsAuto(),
            outline_color: layout_style_paint::style_paint_values::ColorValue(
                source.ResolvedColor(source.OutlineColor(), None),
            ),
            effective_zoom: source.EffectiveZoom(),
        })
    }))
}

/// SVGViewportContainerElement::HasEmptyViewBox().
pub(crate) fn LiveSvgViewBoxIsEmpty(object: &LayoutObject) -> Option<bool> {
    LiveSourceElement(object).map(|element| {
        element
            .and_then(|element| element.SVGViewBox())
            .is_some_and(|view_box| view_box.width <= 0.0 || view_box.height <= 0.0)
    })
}

/// The enclosing form control host of the source Node (the inclusive
/// ancestor that is an <input>, <button>, <select> or <textarea>), walking
/// out of UA shadow trees as EnclosingTextControl does.
pub(crate) fn LiveTextControlHost(object: &LayoutObject) -> Option<Option<u64>> {
    let mut ancestor = Some(object.GetNode()?);
    while let Some(node) = ancestor {
        if node.IsAnyHTMLElement()
            && matches!(node.LocalName(), "input" | "button" | "select" | "textarea")
        {
            return Some(Some(node.Id()));
        }
        ancestor = node.ParentOrShadowHostElement();
    }
    Some(None)
}

/// Source: BoxPaintInvalidator's previous geometry, kept on the LayoutBox
/// (LayoutBox::PreviousSize / PreviousPhysicalContentBoxRect /
/// PreviousSelfVisualOverflowRect / PreviousScrollableOverflowRect). The
/// layout commit saves them after the artifact commits
/// (SavePreviousBoxGeometriesIfNeeded), so PrePaint reads the previous values.
/// `Some(None)` for objects that are not boxes. A replaced box's previous
/// content rect uses its natural dimensions, which SVG roots answer through
/// the resident SVG queries outside a pass.
pub(crate) fn LivePreviousBoxGeometry(
    object: &LayoutObject,
) -> Option<Option<crate::fragment_tree::PreviousBoxGeometry>> {
    Some(ExportPreviousBoxGeometry(object))
}

/// LayoutBox previous geometry including a LayoutReplaced's previous
/// replaced content rect; valid inside a layout pass.
pub(crate) fn ExportPreviousBoxGeometry(
    object: &LayoutObject,
) -> Option<crate::fragment_tree::PreviousBoxGeometry> {
    let object_ptr = object as *const LayoutObject;
    let box_ = unsafe { DynamicTo::<LayoutBox>(object_ptr).as_ref() }?;
    let previous_size = box_.PreviousSize();
    let replaced = DynamicTo::<crate::internal::layout_replaced::LayoutReplaced>(object_ptr);
    Some(crate::fragment_tree::PreviousBoxGeometry {
        size: Size {
            width: Number(previous_size.width),
            height: Number(previous_size.height),
        },
        content_box: ExportInkRect(box_.PreviousPhysicalContentBoxRect()),
        self_visual_overflow: ExportInkRect(box_.PreviousSelfVisualOverflowRect()),
        scrollable_overflow: ExportInkRect(box_.PreviousScrollableOverflowRect()),
        replaced_content: (!replaced.is_null()).then(|| {
            ExportInkRect(
                unsafe { &*replaced }
                    .ReplacedContentRectFrom(&box_.PreviousPhysicalContentBoxRect()),
            )
        }),
    })
}

/// LayoutView::BackgroundRect(); None for other objects.
pub(crate) fn LiveViewBackgroundRect(object: &LayoutObject) -> Option<FragmentPaintRect> {
    unsafe { DynamicTo::<LayoutView>(object as *const LayoutObject).as_ref() }
        .map(|view| ExportInkRect(view.BackgroundRect()))
}

/// LayoutView::PreviousBackgroundRect(); None for other objects.
pub(crate) fn LivePreviousViewBackgroundRect(object: &LayoutObject) -> Option<FragmentPaintRect> {
    unsafe { DynamicTo::<LayoutView>(object as *const LayoutObject).as_ref() }
        .map(|view| ExportInkRect(view.PreviousBackgroundRect()))
}

/// DisplayItemClient::VisualRectOutsetForRasterEffects with its LayoutBox
/// (layout_box.cc:4099-4108) and LayoutSVGShape (layout_svg_shape.cc:664-674)
/// overrides.
pub(crate) fn LiveRasterEffectOutset(
    object: &LayoutObject,
) -> crate::fragment_tree::RasterEffectOutset {
    let object_ptr = object as *const LayoutObject;
    if let Some(box_) = unsafe { DynamicTo::<LayoutBox>(object_ptr).as_ref() } {
        return box_.VisualRectOutsetForRasterEffects();
    }
    if object.IsSVGShape() {
        let style = object.StyleRef();
        return if !style.HasVisibleStroke() {
            unsafe { &*(object_ptr as *const DisplayItemClient) }
                .VisualRectOutsetForRasterEffects()
        } else if style.CapStyle() == foundation::LineCap::kButtCap {
            crate::fragment_tree::RasterEffectOutset::kHalfPixel
        } else {
            crate::fragment_tree::RasterEffectOutset::kWholePixel
        };
    }
    unsafe { &*(object_ptr as *const DisplayItemClient) }.VisualRectOutsetForRasterEffects()
}

/// The source Node id of the nearest LayoutObject ancestor that has a Node:
/// the logical (LayoutObject-tree) parent PrePaint and the client-rect walk
/// reparent out-of-flow occurrences under.
pub(crate) fn LiveLogicalParentNodeId(object: &LayoutObject) -> Option<u64> {
    // Anonymous objects have no logical position of their own.
    if object.IsAnonymous() {
        return None;
    }
    unsafe { object.Parent().as_ref() }?.NearestDOMNodeId()
}

/// Source: core/paint/paint_layer_stacking_node.cc:187-254. The exact
/// comparison projection ForAllChildrenSortedByOrder() uses for a layer
/// whose LayoutObject (or its parent) is a flex/grid item: the shared
/// flex/grid parent's identity and the item's `order`. Chromium compares the
/// parent by LayoutObject identity (cc:218-236); Rechrom carries it as the
/// FragmentData UniqueObjectId, so the id is allocated on that owner first
/// (UniqueId() assumes EnsureId() has run).
pub(crate) fn LivePaintLayerOrder(object: &LayoutObject) -> (Option<u64>, i32) {
    let object_ptr = object as *const LayoutObject as *mut LayoutObject;
    let box_model = DynamicTo::<LayoutBoxModelObject>(object_ptr);
    if box_model.is_null() || unsafe { &*box_model }.Layer().is_null() {
        return (None, 0);
    }
    let parent = object.Parent();
    let is_flex_or_grid =
        |candidate: *mut LayoutObject| {
            let candidate = unsafe { &*candidate };
            candidate.IsFlexibleBox() || candidate.IsLayoutGridOrGridLanes()
        };
    let order_ancestor = if !parent.is_null() && is_flex_or_grid(parent) {
        object_ptr
    } else if !parent.is_null() {
        let grandparent = unsafe { &*parent }.Parent();
        if !grandparent.is_null() && is_flex_or_grid(grandparent) {
            parent
        } else {
            return (None, 0);
        }
    } else {
        return (None, 0);
    };
    let order_parent = unsafe { &*order_ancestor }.Parent();
    if order_parent.is_null() {
        return (None, 0);
    }
    unsafe { &mut *order_parent }
        .GetMutableForPainting()
        .EnsureId();
    let order = if order_ancestor == object_ptr
        && unsafe { &*order_ancestor }.IsOutOfFlowPositioned()
    {
        0
    } else {
        unsafe { &*order_ancestor }.StyleRef().Order()
    };
    (Some(unsafe { &*order_parent }.UniqueId()), order)
}

/// FormControlPaintData from the control element and its style (the
/// LayoutTheme / ThemePainter inputs Chromium reads from the Element).
pub(crate) fn LiveFormControl(
    object: &LayoutObject,
    layout_style: &StyleComputedStyle,
) -> Option<Arc<FormControlPaintData>> {
    // LayoutTheme's control-state reads (layout_theme.cc IsChecked,
    // IsIndeterminate, IsEnabled, IsReadOnly, IsHovered, IsPressed,
    // IsFocused) on the real HTML element.
    let element = LiveSourceElement(object)?.filter(|element| element.IsAnyHTMLElement());
    let focused = element.is_some_and(|element| {
        element
            .GetDocument()
            .IsElementFocused(element.Index())
    });
    let appearance = layout_style.EffectiveAppearance();
    if appearance != AppearanceValue::kNone || focused {
        let mut control = FormControlPaintData {
            appearance,
            ..FormControlPaintData::default()
        };
        if let Some(element) = element {
            let document = element.GetDocument();
            let index = element.Index();
            control.r#type = LiveFormControlType(element);
            control.checked = document.ControlChecked(index);
            control.indeterminate = document.ShouldAppearIndeterminate(index);
            control.is_progress = element.IsHTMLElement("progress");
            control.disabled = LiveIsDisabledFormControl(element);
            control.read_only = element.FastHasAttribute("readonly");
            control.hovered = document.IsElementHovered(index);
            control.active = document.IsElementActive(index);
            control.focused = focused;
            // OutlinePainter uses the computed outline, including the UA
            // :focus-visible rule; focus alone must not override outline:none
            // or add an auto ring alongside an author's non-auto outline.
            // ThemePainter paints no focus indication (theme_painter_
            // default.cc), so a control with an appearance takes the same
            // outline path.
            control.auto_focus_ring =
                focused && layout_style.HasOutline() && layout_style.OutlineStyleIsAuto();
            control.autofilled = element.GetAutofillState() != dom_node::DOMAutofillState::kNotFilled;
            // LayoutProgress::UpdateFromElement (layout_progress.cc:57-65).
            // Export the live element position in the existing form-control
            // payload. A range's step and default value don't apply to progress.
            if control.is_progress {
                if !control.indeterminate {
                    control.value_ratio = Some(document.ProgressPosition(index));
                }
            } else if control.r#type
                == Some(crate::internal::form_control_types::FormControlType::kInputRange)
            {
                control.value_ratio = Some(element.RatioValue());
                // ThemePainterDefault::PaintSliderTrack (theme_painter_default.cc:636-649).
                // Read the same resident LayoutBoxes as hit testing. CSS can
                // size the thumb, so its location cannot be derived from value.
                if let Some(thumb) = document.RangeSliderThumb(index) {
                    let thumb = crate::internal::layout_object::LayoutObjectForNode(
                        document.NodeHandle(thumb),
                    );
                    let thumb = DynamicTo::<LayoutBox>(thumb);
                    let input = DynamicTo::<LayoutBox>(object as *const LayoutObject);
                    if let (Some(input), Some(thumb)) = unsafe { (input.as_ref(), thumb.as_ref()) } {
                        let point = thumb.PhysicalLocation()
                            + (input.BorderOutsets() + input.PaddingOutsets()).Offset();
                        control.slider_thumb_position = (point.left.Round(), point.top.Round());
                    }
                }
            } else if matches!(appearance,
                AppearanceValue::kSliderThumbHorizontal | AppearanceValue::kSliderThumbVertical)
            {
                // SliderThumbElement::IsDisabledFormControl (slider_thumb_element.cc:78-80).
                if let Some(host) = element.OwnerShadowHost() {
                    control.disabled = LiveIsDisabledFormControl(host);
                    let host = crate::internal::layout_object::LayoutObjectForNode(
                        document.NodeHandle(host.Index()),
                    );
                    if let Some(host) = unsafe { host.as_ref() } {
                        let style = host.StyleRef();
                        control.slider_host_accent = style.AccentColorResolved().map(|color| {
                            (layout_style_paint::style_paint_values::ColorValue(color),
                             style.DarkColorScheme())
                        });
                    }
                }
            }
            // ThemePainterDefault::PaintInnerSpinButton (theme_painter_
            // default.cc:732-736): `spin_up` when the SpinButtonElement's
            // GetUpDownState() is kUp and the element is hovered or active.
            // Its `read_only` reads DynamicTo<HTMLFormControlElement> of the
            // spin button itself (lines 738-740), which is never one.
            control.spin_up = document.TextFieldSpinButtonHost(index).is_some()
                && document.SpinButtonUpDownStateIsUp(index)
                && (control.hovered || control.active);
        }
        if appearance == AppearanceValue::kInnerSpinButton {
            // NativeThemeBase::PaintInnerSpinButton paints through the web
            // NativeTheme's PaintArrowButton (native_theme_base.cc:652-689),
            // with the ColorProvider of `style.UsedColorScheme()`
            // (theme_painter_default.cc:750-752).
            control.spin_arrow_theme = object
                .DocumentLayoutFacts()
                .scrollbar_theme
                .as_ref()
                .map(|theme| crate::boundary_types::InnerSpinButtonArrowTheme {
                    uses_fluent_scrollbars: theme.uses_fluent_scrollbars,
                    uses_overlay_scrollbars: theme.uses_overlay_scrollbars,
                    colors: *theme.ColorsForScheme(layout_style.DarkColorScheme()),
                    arrow_icon_typeface: theme.arrow_icon_typeface,
                });
        }
        // ThemePainterDefault::SetupMenuListArrow's LayoutThemeDefault reads
        // (layout_theme_default.cc:91-121).
        if matches!(
            appearance,
            AppearanceValue::kMenulist | AppearanceValue::kMenulistButton
        ) {
            use layout_style::style::menu_list_inner_style::{
                MenuListNativeThemeMetrics, MenuListPopupTheme,
            };
            let metrics = MenuListNativeThemeMetrics {
                scrollbar_up_arrow_width_dip: object
                    .ControlThemeForLayout()
                    .scrollbar_up_arrow
                    .map_or(0, |size| size.width),
                window_to_viewport_scale: object.DevicePixelRatioForLayout() as f32,
            };
            control.menu_list_arrow_width_in_dip = MenuListPopupTheme::MenuListArrowWidthInDIP(metrics);
            control.menu_list_arrow_padding_size = MenuListPopupTheme::ClampedMenuListArrowPaddingSize(
                layout_style.EffectiveZoom(),
                metrics,
            );
        }
        if !layout_style.AccentColor().IsAutoColor() {
            control.accent_color = layout_style_paint::style_paint_values::StyleColor(
                layout_style,
                layout_style.AccentColor().ToStyleColor(),
            );
        }
        Some(Arc::new(control))
    } else {
        None
    }
}

/// The scroll offset PaintPropertyTreeBuilder applies
/// (PaintPropertyTreeBuilder::UpdateScrollAndScrollTranslation,
/// core/paint/paint_property_tree_builder.cc): the box's own
/// PaintLayerScrollableArea::GetScrollOffset. The LayoutView's area owns
/// the page's main scroll offset (layout_view.cc, paint_layer_scrollable_
/// area.cc); a box without an area has none.
pub(crate) fn LiveScrollOffset(object: &LayoutObject) -> Offset {
    let layout_box = DynamicTo::<LayoutBox>(object as *const LayoutObject);
    let area = unsafe { layout_box.as_ref() }
        .map_or(std::ptr::null_mut(), |box_| box_.GetScrollableArea());
    unsafe { area.as_ref() }.map_or(Offset::default(), |area| {
        let current = area.GetScrollOffset();
        Offset {
            x: current.x() as f64,
            y: current.y() as f64,
        }
    })
}

/// TextCombinePainter's inputs for an anonymous LayoutTextCombine: the
/// compressed-text scale and spacing, and the parent inline's emphasis and
/// font size, which it paints after restoring the transform
/// (core/paint/text_combine_painter.cc:35-48).
pub(crate) fn LiveTextCombine(
    object: &LayoutObject,
) -> Option<crate::fragment_tree::TextCombinePaintData> {
    let text_combine =
        unsafe { DynamicTo::<LayoutTextCombine>(object as *const LayoutObject).as_ref() }?;
    let parent_style = unsafe { &*text_combine.Parent() }.StyleRef();
    let scale_x = text_combine.ScaleXForInline().map(f64::from);
    let inline_spacing = scale_x.map_or(0.0, |_| f64::from(text_combine.ComputeInlineSpacing()));
    let wrapper_font = unsafe { &*text_combine.StyleRef().GetFont() };
    let primary_font = wrapper_font.PrimaryFont();
    let text_top_offset = if primary_font.is_null() {
        0.0
    } else {
        let primary_font = unsafe { &*primary_font };
        Number(LayoutUnit::from_f32(
            primary_font.GetFontMetrics().FloatAscent() - primary_font.InternalLeading() / 2.0,
        ))
    };
    Some(crate::fragment_tree::TextCombinePaintData {
        scale_x,
        inline_spacing,
        text_top_offset,
        synthetic_oblique: text_combine.UsingSyntheticOblique(),
        font_size: unsafe { &*parent_style.GetFont() }
            .GetFontDescription()
            .ComputedSize() as f64,
        emphasis: ExportTextCombineEmphasis(parent_style),
    })
}

// SVG layout geometry. Chromium's SVG painters read these members of the
// LayoutSVG objects (LayoutSVGShape path, LocalSVGTransform, viewport). The
// SVG layout package keeps them on its owners and answers through its
// object methods after the pass. `None`
// means the object has no source Node, for which nothing was exported.

pub(crate) fn LiveSvgShape(
    object: &LayoutObject,
) -> Option<Option<&Arc<crate::internal::layout_input::SvgShapeData>>> {
    let element = LiveSourceElement(object)?;
    if element.is_none() || !object.IsSVGShape() {
        return Some(None);
    }
    Some(object.SvgLayout().and_then(|svg| svg.Shape(object).RetainedShape()))
}

/// LayoutSVGImage's paint inputs (svg_image_painter.cc:40-171); `None` for
/// any other object.
pub(crate) fn LiveSvgImage(
    object: &LayoutObject,
) -> Option<Option<crate::internal::layout_input::SvgImagePaintData>> {
    let element = LiveSourceElement(object)?;
    if element.is_none() || !object.IsSVGImage() {
        return Some(None);
    }
    Some(object.SvgLayout().and_then(|svg| svg.ImagePaintData(object)))
}

pub(crate) fn LiveSvgPaintGeometry(
    object: &LayoutObject,
) -> Option<(
    Option<crate::internal::layout_input::TransformMatrix>,
    Option<crate::fragment_tree::SvgViewportGeometry>,
    Option<FragmentPaintRect>,
)> {
    LiveSourceNode(object)?;
    if !object.IsSVG() {
        return Some((None, None, None));
    }
    let Some(svg) = object.SvgLayout() else {
        return Some((None, None, None));
    };
    let (transform, viewport, visual_rect) = svg.PaintGeometry(object);
    Some((
        transform,
        viewport,
        visual_rect.map(|rect| FragmentPaintRect {
            offset: Offset {
                x: rect.x() as f64,
                y: rect.y() as f64,
            },
            size: Size {
                width: rect.width() as f64,
                height: rect.height() as f64,
            },
        }),
    ))
}

/// The authored viewBox of the element, or for an SVG child the nearest
/// viewport's resolved size (SVGResources::ReferenceBoxForEffects(kViewBox)).
pub(crate) fn LiveSvgViewBox(
    object: &LayoutObject,
) -> Option<Option<crate::internal::layout_input::SvgViewBoxData>> {
    let element = LiveSourceElement(object)?;
    if object.IsSVGChild() {
        if let Some(svg) = object.SvgLayout() {
            let size = svg.ViewportSize(object);
            return Some(Some(crate::internal::layout_input::SvgViewBoxData {
                width: size.width() as f64,
                height: size.height() as f64,
                ..Default::default()
            }));
        }
    }
    Some(element.and_then(|element| element.SVGViewBox()))
}

// Ink overflow read from the fragment itself, as Chromium's painters read
// PhysicalBoxFragment / FragmentItem InkOverflowRect (stage 3 of the
// borrowed-view boundary). Order: self, contents, ink, filtered ink.

/// A box fragment's computed ink overflow; all `None` until computed.
pub(crate) fn LiveBoxInkOverflow(fragment: &PhysicalBoxFragment) -> [Option<FragmentPaintRect>; 4] {
    if !fragment.IsInkOverflowComputed() {
        return [None; 4];
    }
    let ink_overflow = fragment.InkOverflowRect();
    let box_model = DynamicTo::<LayoutBoxModelObject>(fragment.GetLayoutObject());
    // Source: core/paint/box_fragment_painter.cc:2122-2133.
    let filtered = unsafe { box_model.as_ref() }
        .map(|box_model| ExportInkRect(box_model.ApplyFiltersToRect(&ink_overflow)));
    [
        Some(ExportInkRect(fragment.SelfInkOverflowRect())),
        Some(ExportInkRect(fragment.ContentsInkOverflowRect())),
        Some(ExportInkRect(ink_overflow)),
        filtered,
    ]
}

/// Entry `which` of LiveBoxInkOverflow alone (0 self, 1 contents, 2 ink,
/// 3 filtered ink): a painter reads one rect, so only that one is computed
/// (the filtered rect alone runs ApplyFiltersToRect).
pub(crate) fn LiveBoxInkOverflowAt(
    fragment: &PhysicalBoxFragment,
    which: usize,
) -> Option<FragmentPaintRect> {
    if !fragment.IsInkOverflowComputed() {
        return None;
    }
    match which {
        0 => Some(ExportInkRect(fragment.SelfInkOverflowRect())),
        1 => Some(ExportInkRect(fragment.ContentsInkOverflowRect())),
        2 => Some(ExportInkRect(fragment.InkOverflowRect())),
        3 => {
            // Source: core/paint/box_fragment_painter.cc:2122-2133.
            let box_model = DynamicTo::<LayoutBoxModelObject>(fragment.GetLayoutObject());
            unsafe { box_model.as_ref() }.map(|box_model| {
                ExportInkRect(box_model.ApplyFiltersToRect(&fragment.InkOverflowRect()))
            })
        }
        _ => None,
    }
}

/// Entry `which` of LiveItemInkOverflow alone.
pub(crate) fn LiveItemInkOverflowAt(item: &FragmentItem, which: usize) -> Option<FragmentPaintRect> {
    if let Some(box_fragment) = unsafe { item.BoxFragment().as_ref() } {
        return LiveBoxInkOverflowAt(box_fragment, which);
    }
    match which {
        0 => Some(ExportInkRect(item.SelfInkOverflowRect())),
        2 => Some(ExportInkRect(item.InkOverflowRect())),
        _ => None,
    }
}

/// An inline item's ink overflow (FragmentItem::SelfInkOverflowRect /
/// InkOverflowRect). Chromium never paints an item whose ink overflow is
/// uncomputed: PaintLayer::UpdateDescendantDependentFlags runs
/// RecalcVisualOverflow before PrePaint (paint_layer.cc:386-514), and the
/// layout lifecycle marks the painting layer whenever ink is invalidated.
pub(crate) fn LiveItemInkOverflow(item: &FragmentItem) -> [Option<FragmentPaintRect>; 4] {
    if let Some(box_fragment) = unsafe { item.BoxFragment().as_ref() } {
        return LiveBoxInkOverflow(box_fragment);
    }
    [
        Some(ExportInkRect(item.SelfInkOverflowRect())),
        None,
        Some(ExportInkRect(item.InkOverflowRect())),
        None,
    ]
}

/// A text item's shaped glyph ink in item-local physical coordinates: the
/// glyph stage of InkOverflow::ComputeTextInkOverflow (ink_overflow.cc:
/// 439-489), without decoration, emphasis or shadow overflow. `None` for SVG
/// text, symbol markers and items without a ShapeResult.
pub(crate) fn LiveTextGlyphInk(
    item: &FragmentItem,
    items: &crate::fragment_items::FragmentItems,
) -> Option<FragmentPaintRect> {
    if !item.IsText() || item.IsSvgText() || item.IsSymbolMarker() {
        return None;
    }
    let text_info = item.TextPaintInfo(items);
    if text_info.shape_result.is_null() {
        return None;
    }
    let style = item.Style();
    let logical = crate::internal::ink_overflow::InkOverflow::ComputeTextGlyphInkOverflow(
        &item.GetUsedFont(),
        &text_info,
        style,
    );
    let converter = WritingModeConverter::new(
        foundation::WritingDirectionMode::new(
            style.GetWritingMode(),
            foundation::TextDirection::kLtr,
        ),
        item.Size(),
    );
    Some(ExportInkRect(converter.ToPhysicalRect(logical)))
}

/// The hit-test overflow clip rect when
/// the box clips overflow (box_fragment_painter.cc NodeAtPoint).
pub(crate) fn LiveBoxHitTestOverflowClip(
    fragment: &PhysicalBoxFragment,
    clips: bool,
) -> Option<FragmentPaintRect> {
    clips.then(|| {
        ExportInkRect(fragment.OverflowClipRect(
            foundation::OverlayScrollbarClipBehavior::kExcludeOverlayScrollbarSizeForHitTesting,
        ))
    })
}

/// PhysicalBoxFragment::PixelSnappedScrolledContentOffset().
pub(crate) fn LiveBoxScrolledContentOffset(fragment: &PhysicalBoxFragment) -> Offset {
    if fragment.GetLayoutObject().is_null() {
        return Offset::default();
    }
    let scrolled = fragment.PixelSnappedScrolledContentOffset();
    Offset {
        x: scrolled.x() as f64,
        y: scrolled.y() as f64,
    }
}

/// LayoutBox::SelfVisualOverflowRect()
/// (box_painter.cc:124-129).
pub(crate) fn LiveBoxSelfVisualOverflow(fragment: &PhysicalBoxFragment) -> Option<FragmentPaintRect> {
    unsafe { DynamicTo::<LayoutBox>(fragment.GetLayoutObject()).as_ref() }
        .map(|layout_box| ExportInkRect(layout_box.SelfVisualOverflowRect()))
}

/// Source: core/paint/box_fragment_painter.cc:2492-2510 and
/// fragment_item.cc:1090-1109. A text item's point-test rectangle relative to
/// the item: LayoutTextCombine's compressed bounds when present, otherwise
/// FragmentItem's pixel-snapped ordinary bounds.
pub(crate) fn LiveTextHitTestBounds(item: &FragmentItem) -> Option<FragmentPaintRect> {
    if !item.IsText() || item.IsSvgText() {
        return None;
    }
    let object = item.GetLayoutObject();
    let text_combine = if object.is_null() {
        std::ptr::null_mut()
    } else {
        DynamicTo::<LayoutTextCombine>(unsafe { &*object }.Parent())
    };
    let mut bounds = if text_combine.is_null() {
        item.ComputeTextBoundsRectForHitTest(PhysicalOffset::default(), false)
    } else {
        unsafe { &*text_combine }.ComputeTextBoundsRectForHitTest(item, &PhysicalOffset::default())
    };
    bounds.offset -= item.RectInContainerFragment().offset;
    Some(FragmentPaintRect {
        offset: Offset {
            x: Number(bounds.offset.left),
            y: Number(bounds.offset.top),
        },
        size: Size {
            width: Number(bounds.size.width),
            height: Number(bounds.size.height),
        },
    })
}
