use crate::visit::FragmentPaintPropertyTreeBuilder;
use paint_artifact::{paint_property_tree::PaintPropertyRole, PaintRect};
use crate::walk::{
    CullRectChangeNeedsRepaint, FilterTaintChanged,
    OwnFilterOriginTainted, PrePaintTreeWalk,
    SetLayerNeedsRepaintOnCullRectChange,
};
use paint_properties::{
    ClipsOverflow, EnclosingMaskClipRect, HasFilterThatMovesPixels, HasPerspective,
    NeedsOverflowClip, NeedsPaintOffsetTranslation, PaintTreeNode, PixelSnappedRect,
    PropertyTreeState, ResolveClipPath, ResolveFragmentGeometry, ResolveMaskLayers,
    SvgTransformToPixelSnappedBorderBox, TransformPropertyRoles,
};
use layout::result::{FieldsetPaintData, FragmentPaintData, ScrollContainerPaintData, ScrollbarPaintAxis, ScrollbarPaintData};
use paint_input_types::{FragmentPaintRect, PaintResources};
use layout::values::{NodeKind, Overflow, Position};
use paint_input_types::layout_input::{
    Offset, PaintPathCommand, PaintPathVerb, Size, SvgShapeData,
    SvgShapeGeometry, TransformMatrix,
};
use paint_input_types::paint_input::{
    BackgroundBox, BackgroundImageLayer, ClipPathCircle, ClipPathLength, ClipPathPaint,
    ClipPathRadiusKind, ClipPathShapeRadius, PaintColorStop,
    PaintFilterOperation, PaintFilterType, PaintMaskImageState, PaintMaskLayer, PaintShader,
};
use std::sync::Arc;

#[test]
fn cull_change_preserves_drawing_and_selection_invalidation_reasons() {
    use foundation::PaintInvalidationReason::{kJustCreated, kNone};
    let mut fragment = FragmentPaintData::default();
    fragment.paint.selection_client_id = 42;
    fragment.paint.selection_client_invalidation_reason = Some(kNone);
    for reason in [kNone, kJustCreated] {
        fragment.paint.display_item_client_invalidation_reason = Some(reason);
        SetLayerNeedsRepaintOnCullRectChange(&fragment);
        assert_eq!(fragment.paint.display_item_client_invalidation_reason, Some(reason));
        assert_eq!(fragment.paint.selection_client_invalidation_reason, Some(kNone));
    }
}

#[test]
fn incomplete_previous_paint_repaints_when_cull_rect_changes() {
    let old = PaintRect {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 10.0,
    };
    let expanded = PaintRect { width: 20.0, ..old };
    assert!(CullRectChangeNeedsRepaint(
        paint_artifact::PaintResult::kMayBeClippedByCullRect,
        Some(Some(old)),
        Some(Some(old)),
        Some(expanded),
        Some(old),
    ));
    assert!(!CullRectChangeNeedsRepaint(
        paint_artifact::PaintResult::kFullyPainted,
        Some(Some(old)),
        Some(Some(old)),
        Some(expanded),
        Some(old),
    ));
}

#[test]
fn pixel_snapping_uses_physical_pixels() {
    let rect = PaintRect {
        x: 20.0,
        y: 20.5,
        width: 272.0,
        height: 14.0,
    };
    assert_eq!(PixelSnappedRect(&rect, 1.0).y, 21.0);
    assert_eq!(PixelSnappedRect(&rect, 2.0), rect);
}

#[test]
fn text_line_top_snap_precedes_transform_subpixel_projection() {
    let mut node = PaintTreeNode::default();
    // Chromium rounds the CSS LayoutUnit line top, before device scaling.
    assert_eq!(node.RoundedPaintY(184.5), 185.0);
    assert_eq!(node.RoundedPaintY(-1.5), -1.0);

    // DPR does not participate in LayoutUnit::Round.
    node.pixel_snap_scale = 2.0;
    assert_eq!(node.RoundedPaintY(184.5), 185.0);
    assert_eq!(node.RoundedPaintY(-1.5), -1.0);
    assert_eq!(node.RoundedPaintY(114.75), 115.0);

    // Fractional DPR likewise leaves CSS rounding unchanged.
    node.pixel_snap_scale = 1.25;
    assert_eq!(node.RoundedPaintY(58.0), 58.0);
    assert_eq!(node.RoundedPaintY(276.4), 276.0);
}

#[test]
fn moving_pixel_filters_and_perspective_require_infinite_cull() {
    let mut filter = PaintFilterOperation::default();
    filter.r#type = PaintFilterType::kBrightness;
    assert!(!HasFilterThatMovesPixels(&[filter.clone()]));
    filter.r#type = PaintFilterType::kBlur;
    assert!(HasFilterThatMovesPixels(&[filter]));

    let mut matrix = TransformMatrix::default();
    assert!(!HasPerspective(&matrix));
    matrix.values[11] = -0.01;
    assert!(HasPerspective(&matrix));
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn moving_filter_is_infinite_locally_without_setting_the_subtree_flag() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.paint_layer_state_is_authoritative = true;
    fragment.paint.paint_layer_client_id = 41;
    fragment.paint.paint_layer_is_self_painting = true;
    fragment.paint.effective_zoom = 2.0;
    fragment.paint.paint_layer_filter_reference_box =
        Some(paint_input_types::FragmentPaintRect {
            offset: Offset { x: 3.0, y: 4.0 },
            size: Size {
                width: 40.0,
                height: 50.0,
            },
        });
    fragment.paint.paint_layer_filter_viewport = Some(Size {
        width: 100.0,
        height: 80.0,
    });
    fragment.paint.overflow_x = Overflow::kHidden;
    fragment.paint.overflow_y = Overflow::kHidden;
    fragment.size = Size {
        width: 20.0,
        height: 20.0,
    };
    let mut blur = PaintFilterOperation::default();
    blur.r#type = PaintFilterType::kBlur;
    let cull = PaintRect {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        Some(cull),
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );
    assert!(node.cull_rect.is_none());
    assert!(node.self_cull_rect.is_none());
    assert!(
        !node
            .cache
            .as_ref()
            .unwrap()
            .children
            .subtree_should_use_infinite_cull_rect
    );
    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            node.properties.nodes.effect.state(access).filter_reference_box,
            Some(PaintRect {
                x: 1.5,
                y: 2.0,
                width: 20.0,
                height: 25.0,
            })
        );
        assert_eq!(
            node.properties.nodes.effect.state(access).filter_viewport,
            Some(PaintRect {
                x: 0.0,
                y: 0.0,
                width: 50.0,
                height: 40.0,
            })
        );
    });
}

#[test]
fn layout_view_gets_a_paint_offset_translation_slot_at_zero_offset() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_layout_view = true;
    assert!(NeedsPaintOffsetTranslation(
        &fragment,
        fragment.Style()
    ));

    let geometry = ResolveFragmentGeometry(
        &fragment,
        fragment.offset,
        Offset::default(),
        Offset::default(),
    );
    let transforms = &geometry.transforms;
    assert!(geometry.applies_paint_offset_translation);
    assert_eq!(transforms.len(), 1);
    assert_eq!(transforms[0], Default::default());
}

#[test]
fn paint_offset_translation_rounds_in_css_pixels_at_high_dpr() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_layout_view = true;
    fragment.resources = Some(Arc::new(PaintResources {
        device_pixel_ratio: 2.0,
        ..Default::default()
    }));

    let geometry = ResolveFragmentGeometry(
        &fragment,
        fragment.offset,
        Offset { x: 0.3, y: 0.0 },
        Offset::default(),
    );
    let transforms = &geometry.transforms;
    assert_eq!(transforms[0].values[12], 0.0);
    assert_eq!(geometry.paint_offset.x, 0.3);
}

#[test]
fn svg_root_transform_snaps_residual_and_scales_only_document_root() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.source_kind = NodeKind::kSvgRoot;
    fragment.size = Size {
        width: 100.0,
        height: 99.984375,
    };
    fragment.paint.svg_viewport = Some(Default::default());
    let paint_offset = Offset { x: 0.0, y: 0.5 };

    let inline =
        SvgTransformToPixelSnappedBorderBox(&fragment, paint_offset, 1.0)
            .unwrap();
    assert_eq!(inline.values[12], 0.0);
    assert_eq!(inline.values[13], 1.0);
    assert_eq!(inline.values[0], 1.0);
    assert_eq!(inline.values[5], 1.0);

    fragment
        .paint
        .svg_viewport
        .as_mut()
        .unwrap()
        .is_document_element = true;
    let document =
        SvgTransformToPixelSnappedBorderBox(&fragment, paint_offset, 1.0)
            .unwrap();
    assert_eq!(document.values[12], 0.0);
    assert_eq!(document.values[13], 1.0);
    assert_eq!(document.values[0], 1.0);
    assert_eq!(document.values[5], 99.0 / 99.984375);
}

#[test]
fn inline_svg_pixel_snap_adjustment_chooses_uniform_or_nonuniform_scale() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.source_kind = NodeKind::kSvgRoot;
    fragment.paint.svg_viewport = Some(Default::default());
    fragment
        .paint
        .svg_viewport
        .as_mut()
        .unwrap()
        .inline_root_pixel_snapping_scale_adjustment = true;
    fragment.size = Size {
        width: 100.4,
        height: 99.8,
    };

    let uniform = SvgTransformToPixelSnappedBorderBox(
        &fragment,
        Offset::default(),
        1.0,
    )
    .unwrap();
    assert_eq!(uniform.values[0], 100.0 / 100.4);
    assert_eq!(uniform.values[5], 100.0 / 100.4);

    fragment.size = Size {
        width: 1000.4,
        height: 10.4,
    };
    let nonuniform = SvgTransformToPixelSnappedBorderBox(
        &fragment,
        Offset::default(),
        1.0,
    )
    .unwrap();
    assert_eq!(nonuniform.values[0], 1000.0 / 1000.4);
    assert_eq!(nonuniform.values[5], 10.0 / 10.4);
}

#[test]
fn svg_root_transform_snaps_in_artifact_device_space() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.source_kind = NodeKind::kSvgRoot;
    fragment.size = Size {
        width: 100.0,
        height: 100.0,
    };
    fragment.paint.svg_viewport = Some(Default::default());

    let transform = SvgTransformToPixelSnappedBorderBox(
        &fragment,
        Offset { x: 0.0, y: 1314.5 },
        2.0,
    )
    .unwrap();

    assert_eq!(transform.values[13], 1314.5);

    // The LOCAL paint offset snaps in device space.
    let property_space =
        SvgTransformToPixelSnappedBorderBox(&fragment, Offset { x: 0.4, y: 0.4 }, 2.0)
            .unwrap();
    assert_eq!(property_space.values[12], 0.5);
    assert_eq!(property_space.values[13], 0.5);

    fragment.size.width = 0.04;
    fragment
        .paint
        .svg_viewport
        .as_mut()
        .unwrap()
        .is_document_element = true;
    let tiny_document = SvgTransformToPixelSnappedBorderBox(
        &fragment,
        Offset::default(),
        2.0,
    )
    .unwrap();
    assert_eq!(tiny_document.values[0] * fragment.ViewSize().width, 0.5);
}

#[test]
fn sticky_translation_rounds_total_and_retains_local_remainder() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.position = Position::kSticky;
    fragment.paint.sticky_constraint = Some(Default::default());
    fragment.paint.sticky_offset.x = 0.5;

    let geometry = ResolveFragmentGeometry(
        &fragment,
        fragment.offset,
        Offset { x: 0.25, y: 0.0 },
        Offset::default(),
    );
    let transforms = &geometry.transforms;
    assert_eq!(transforms.len(), 2);
    assert_eq!(transforms[1].values[12], 1.0);
    assert_eq!(geometry.sticky_pixel_snap_offset.x, 0.25);
    assert_eq!(geometry.paint_offset.x, -0.25);

    fragment.paint.sticky_offset.x = 0.0;
    let geometry = ResolveFragmentGeometry(
        &fragment,
        fragment.offset,
        Offset { x: -0.5, y: 0.0 },
        Offset::default(),
    );
    let transforms = &geometry.transforms;
    assert_eq!(transforms[1].values[12], 0.0);
    assert_eq!(geometry.sticky_pixel_snap_offset.x, -0.5);
    assert_eq!(geometry.paint_offset.x, -0.5);
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn independent_transform_properties_keep_source_order_and_slots() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;

    assert_eq!(
        TransformPropertyRoles(&fragment, fragment.Style().expect("live source style")),
        vec![
            PaintPropertyRole::Translate,
            PaintPropertyRole::Rotate,
            PaintPropertyRole::Scale,
            PaintPropertyRole::Offset,
            PaintPropertyRole::Transform,
        ]
    );
    let geometry = ResolveFragmentGeometry(
        &fragment,
        fragment.offset,
        Offset::default(),
        Offset::default(),
    );
    let transforms = &geometry.transforms;
    assert!(geometry.applies_paint_offset_translation);
    assert_eq!(transforms.len(), 6);

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );
    assert!(Arc::ptr_eq(
        &node.pre_transform,
        node.paint_offset_translation
            .as_ref()
            .expect("CSS transform properties follow paint-offset translation"),
    ));
    assert!(!Arc::ptr_eq(
        &node.pre_transform,
        &node.properties.nodes.transform,
    ));
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn will_change_effects_retain_identity_nodes_and_additional_transform_reason() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.display_item_client_id = 1;

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );
    let roles: Vec<_> = node
        .cache
        .as_ref()
        .unwrap()
        .own_keys
        .iter()
        .map(|(_, key)| key.role)
        .collect();
    assert!(roles.contains(&PaintPropertyRole::Effect));
    assert!(roles.contains(&PaintPropertyRole::Filter));
    paint_artifact::property_cell::with_access(|access| {
        let filter = node.properties.nodes.effect.state(access);
        assert!(filter
            .direct_compositing_reasons
            .Has(foundation::CompositingReason::kWillChangeFilter));
        assert!(filter
            .direct_compositing_reasons
            .Has(foundation::CompositingReason::kWillChangeTransform));
        let effect = filter.parent.as_ref().expect("filter parent effect").state(access);
        assert!(effect
            .direct_compositing_reasons
            .Has(foundation::CompositingReason::kWillChangeOpacity));
        assert!(effect
            .direct_compositing_reasons
            .Has(foundation::CompositingReason::kWillChangeTransform));
    });
}

#[test]
fn printing_does_not_create_a_backdrop_filter_effect() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_printing = true;
    fragment.paint.display_item_client_id = 1;
    use paint_properties::engine::AppliesBackdropFilter;
    let filters = [PaintFilterOperation::default()];
    assert!(AppliesBackdropFilter(false, &filters));
    assert!(!AppliesBackdropFilter(true, &filters));

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    assert_eq!(node.properties.nodes.effect.id, 0);
    assert!(!node.applies_backdrop_filter);
    assert!(node
        .cache
        .as_ref()
        .unwrap()
        .own_keys
        .iter()
        .all(|(_, key)| key.role != PaintPropertyRole::BackdropFilterClip
            && key.role != PaintPropertyRole::Effect));
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn backdrop_effect_appends_foreground_filters_but_not_box_reflection() {
    use paint_artifact::cc::paint::filter_operation::FilterType;

    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.display_item_client_id = 1;
    fragment.size = Size {
        width: 40.0,
        height: 30.0,
    };
    // TODO(LB-fixture): supply backdrop_filters opacity(0.25) on the live ComputedStyle.

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    paint_artifact::property_cell::with_access(|access| {
        let foreground = node.properties.nodes.effect.state(access);
        let backdrop = foreground
            .parent
            .as_ref()
            .expect("foreground filter must follow the primary backdrop effect").state(access);
        let operations = backdrop
            .backdrop_filters
            .canonical()
            .expect("box reflection belongs only to the foreground chain");
        assert_eq!(operations.size(), 2);
        assert_eq!(operations.at(0).r#type(), FilterType::OPACITY);
        assert_eq!(operations.at(1).r#type(), FilterType::GRAYSCALE);
        assert_eq!(
            backdrop.filter_reference_box,
            Some(PaintRect {
                width: 40.0,
                height: 30.0,
                ..PaintRect::default()
            })
        );
        let foreground_operations = foreground
            .filters
            .canonical()
            .expect("resolved box reflection is a canonical reference filter");
        assert_eq!(foreground_operations.size(), 2);
        assert_eq!(foreground_operations.at(0).r#type(), FilterType::GRAYSCALE);
        assert_eq!(foreground_operations.at(1).r#type(), FilterType::REFERENCE);
    });
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn transform_cull_optimization_consumes_the_retained_paint_result() {
    let cull = PaintRect {
        width: 100.0,
        height: 100.0,
        ..PaintRect::default()
    };
    let build = |active_animation, previous_paint_result| {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.size = Size {
            width: 20.0,
            height: 20.0,
        };
        let mut walk = PrePaintTreeWalk::default();
        FragmentPaintPropertyTreeBuilder::new(&mut walk)
            .with_previous_paint_result(previous_paint_result)
            .BuildNode(
                &fragment,
                Some(cull),
                false,
                PropertyTreeState::default(),
                None,
                0,
                true,
                true,
                Offset::default(),
                false,
                None,
                false,
                None,
                None,
                false,
                false,
            )
    };

    let incomplete = build(false, paint_artifact::PaintResult::kMayBeClippedByCullRect);
    assert!(incomplete.cull_rect.is_some());
    let fully_painted = build(false, paint_artifact::PaintResult::kFullyPainted);
    assert!(fully_painted.cull_rect.is_none());
    assert!(
        !fully_painted
            .cache
            .as_ref()
            .unwrap()
            .children
            .subtree_should_use_infinite_cull_rect
    );
    let active = build(true, paint_artifact::PaintResult::kMayBeClippedByCullRect);
    assert!(active.cull_rect.is_none());
    assert!(
        !active
            .cache
            .as_ref()
            .unwrap()
            .children
            .subtree_should_use_infinite_cull_rect
    );
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn canvas_subtree_rejects_tainted_filters_and_foreground_taint_propagates() {
    let build = |mut fragment: FragmentPaintData| {
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.display_item_client_id = 1;
        fragment.size = Size {
            width: 40.0,
            height: 30.0,
        };
        let mut walk = PrePaintTreeWalk::default();
        FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        )
    };
    let mut untainted = FragmentPaintData::default();
    let untainted = build(untainted);
    assert!(!OwnFilterOriginTainted(&untainted));

    let shadow = PaintFilterOperation {
        r#type: PaintFilterType::kDropShadow,
        uses_current_color: true,
        ..Default::default()
    };

    let mut foreground = FragmentPaintData::default();
    let foreground = build(foreground);
    paint_artifact::property_cell::with_access(|access| {
        assert!(foreground.properties.nodes.effect.state(access).filters.origin_tainted());
        assert!(
            foreground
                .properties
                .nodes
                .effect.state(access)
                .compositor
                .is_in_tainted_subtree
        );
    });
    assert!(OwnFilterOriginTainted(&foreground));
    assert!(FilterTaintChanged(false, &foreground));
    assert!(FilterTaintChanged(true, &untainted));
    let mut inherited_only = PaintTreeNode::default();
    inherited_only.properties.nodes.effect = foreground.properties.nodes.effect.clone();
    assert!(!OwnFilterOriginTainted(&inherited_only));

    let mut canvas_foreground = FragmentPaintData::default();
    canvas_foreground.paint.canvas_draw_element_enabled = true;
    canvas_foreground.paint.is_in_canvas_subtree = true;
    let canvas_foreground = build(canvas_foreground);
    paint_artifact::property_cell::with_access(|access| {
        assert!(canvas_foreground.properties.nodes.effect.state(access).filters.is_empty());
        assert!(
            !canvas_foreground
                .properties
                .nodes
                .effect.state(access)
                .compositor
                .has_filter_info
        );
        assert!(
            !canvas_foreground
                .properties
                .nodes
                .effect.state(access)
                .compositor
                .is_in_tainted_subtree
        );
    });

    let mut drawable_canvas = FragmentPaintData::default();
    drawable_canvas
        .paint
        .additional_compositing_reasons
        .Put(foundation::CompositingReason::kCanvasChild);
    // TODO(LB-fixture): supply filters opacity(0.5) on the live ComputedStyle.
    drawable_canvas.paint.scrollbars = Some(Arc::new(ScrollbarPaintData {
        horizontal: Some(ScrollbarPaintAxis::default()),
        uses_overlay_scrollbars: true,
        ..Default::default()
    }));
    let drawable_canvas = build(drawable_canvas);
    paint_artifact::property_cell::with_access(|access| {
        assert!(
            drawable_canvas
                .properties
                .nodes
                .effect.state(access)
                .compositor
                .is_in_drawable_canvas_subtree
        );
        let scrollbar_effect = drawable_canvas
            .horizontal_scrollbar_properties
            .as_ref()
            .expect("overlay canvas scrollbar effect")
            .effect.state(access);
        assert!(scrollbar_effect.compositor.is_in_drawable_canvas_subtree);
        assert!(!scrollbar_effect
            .direct_compositing_reasons
            .Has(foundation::CompositingReason::kActiveOpacityAnimation));
    });

    let mut canvas_backdrop = FragmentPaintData::default();
    canvas_backdrop.paint.canvas_draw_element_enabled = true;
    canvas_backdrop.paint.is_in_canvas_subtree = true;
    let canvas_backdrop = build(canvas_backdrop);
    paint_artifact::property_cell::with_access(|access| {
        assert!(canvas_backdrop
            .properties
            .nodes
            .effect.state(access)
            .backdrop_filters
            .is_empty());
        assert!(
            !canvas_backdrop
                .properties
                .nodes
                .effect.state(access)
                .compositor
                .has_backdrop_filter_info
        );
    });
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn svg_children_do_not_get_html_paint_offset_translation() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.source_kind = NodeKind::kSvgForeignObject;
    assert!(!NeedsPaintOffsetTranslation(
        &fragment,
        fragment.Style()
    ));
}

#[test]
fn svg_foreign_object_mask_clip_uses_css_descendant_overflow_bounds() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.source_kind = NodeKind::kSvgForeignObject;
    // Layout exports LocalBoundingBoxIncludingSelfPaintingDescendants for
    // a no-clip foreignObject mask. The negative origin and oversized
    // extent represent descendant overflow outside the element itself.
    fragment.paint.css_mask_bounding_box = Some(FragmentPaintRect {
        offset: Offset { x: -8.0, y: -6.0 },
        size: Size {
            width: 140.0,
            height: 120.0,
        },
    });
    let mut node = PaintTreeNode::default();
    node.SetOwnedFragmentForTesting(&fragment);
    node.paint_offset = Offset { x: 20.0, y: 30.0 };

    assert_eq!(
        node.ResolvedMaskClipRect(),
        Some(PaintRect {
            x: 12.0,
            y: 24.0,
            width: 140.0,
            height: 120.0,
        })
    );
}

#[test]
#[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
fn svg_clip_path_does_not_reapply_parent_paint_offset() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.source_kind = NodeKind::kSvgShape;
    fragment.size = Size {
        width: 100.0,
        height: 60.0,
    };

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            node.properties.nodes.clip.state(access).rect,
            Some(PaintRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 60.0,
            })
        );
    });
}

#[test]
#[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
fn svg_clip_path_stroke_box_requires_exact_layout_geometry() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.source_kind = NodeKind::kSvgShape;
    fragment.size = Size {
        width: 100.0,
        height: 60.0,
    };

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            node.properties.nodes.clip.state(access).clip_path_error.as_deref(),
            Some("exact SVG stroke-box geometry is not exported by Layout")
        );
    });
}

#[test]
#[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
fn geometry_box_clip_path_uses_contoured_border_geometry() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.size = Size {
        width: 100.0,
        height: 60.0,
    };

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    paint_artifact::property_cell::with_access(|access| {
        assert!(node.properties.nodes.clip.state(access).clip_path_error.is_none());
        assert!(!node.local_clip_path.is_empty());
        assert_eq!(
            node.properties.nodes.clip.state(access).rect,
            Some(PaintRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 60.0,
            })
        );
    });
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn geometry_box_clip_path_rejects_unrepresented_corner_curvature() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.size = Size {
        width: 100.0,
        height: 60.0,
    };

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            node.properties.nodes.clip.state(access).clip_path_error.as_deref(),
            Some("clip-path geometry-box with non-round corner-shape")
        );
    });
}

#[test]
#[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
fn unavailable_shape_clip_path_does_not_become_none_or_a_fabricated_path() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.size = Size {
        width: 100.0,
        height: 60.0,
    };

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );

    assert!(node.applies_clip_path);
    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            node.properties.nodes.clip.state(access).clip_path_error.as_deref(),
            Some("clip-path shape()/ray() is unsupported")
        );
    });
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn direct_reason_on_layout_inline_requires_self_painting_layer() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_layout_inline = true;
    assert!(!NeedsPaintOffsetTranslation(
        &fragment,
        fragment.Style()
    ));
    fragment.paint.paint_layer_is_self_painting = true;
    assert!(NeedsPaintOffsetTranslation(
        &fragment,
        fragment.Style()
    ));
}

#[test]
fn svg_root_overflow_clip_follows_computed_overflow() {
    let mut svg = FragmentPaintData::default();
    svg.paint.has_source = true;
    svg.paint.establishes_paint_state = true;
    svg.paint.source_kind = NodeKind::kSvgRoot;
    svg.paint.is_layout_box = true;

    // Chromium's NeedsOverflowClip(LayoutSVGRoot) permits outermost SVG
    // ink overflow when the computed overflow axes are visible.
    assert!(!ClipsOverflow(&svg));
    svg.paint.overflow_x = Overflow::kHidden;
    svg.paint.overflow_y = Overflow::kHidden;
    svg.paint.should_clip_overflow_along_either_axis = true;
    svg.paint.should_clip_overflow_along_both_axes = true;
    assert!(ClipsOverflow(&svg));
}

#[test]
fn replaced_image_without_rounding_does_not_create_redundant_overflow_clip() {
    let mut image = FragmentPaintData::default();
    image.paint.has_source = true;
    image.paint.establishes_paint_state = true;
    image.paint.is_layout_box = true;
    image.paint.replaced_content =
        Some(layout::result::ReplacedContentPaintData {
            respects_css_overflow: false,
            clips_to_content_box: true,
            is_image: true,
            ..Default::default()
        });
    assert!(!NeedsOverflowClip(&image));
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn inner_border_radius_clip_precedes_rectangular_overflow_clip() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_layout_box = true;
    fragment.paint.should_clip_overflow_along_either_axis = true;
    fragment.paint.should_clip_overflow_along_both_axes = true;
    fragment.paint.display_item_client_id = 1;
    fragment.paint.overflow_x = Overflow::kHidden;
    fragment.paint.overflow_y = Overflow::kHidden;
    fragment.size = Size {
        width: 100.0,
        height: 80.0,
    };
    let radius = paint_input_types::paint_input::PaintCornerRadius { x: 8.0, y: 8.0 };

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );
    let roles: Vec<_> = node
        .cache
        .as_ref()
        .unwrap()
        .own_keys
        .iter()
        .map(|(_, key)| key.role)
        .collect();
    let inner = roles
        .iter()
        .position(|role| *role == PaintPropertyRole::InnerBorderRadiusClip)
        .unwrap();
    let overflow = roles
        .iter()
        .position(|role| *role == PaintPropertyRole::OverflowClip)
        .unwrap();
    assert!(inner < overflow);
    assert!(node.local_inner_border_radius_clip.is_some());
    assert!(node.local_inner_border_radius_radii.HasRadius());
    paint_artifact::property_cell::with_access(|access| {
        assert!(!node.contents_properties.nodes.clip.state(access).radii.HasRadius());
        assert!(node
            .contents_properties
            .nodes
            .clip.state(access)
            .parent
            .as_ref()
            .is_some_and(|clip| clip.state(access).radii.HasRadius()));
    });
}

#[test]
fn overflow_controls_outside_border_get_their_own_clip_slot() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_layout_box = true;
    fragment.paint.display_item_client_id = 1;
    fragment.size = Size {
        width: 100.0,
        height: 80.0,
    };
    for scrollbars in [
        ScrollbarPaintData {
            vertical: Some(ScrollbarPaintAxis {
                track_offset: Offset { x: 95.0, y: 0.0 },
                track_size: Size {
                    width: 10.0,
                    height: 80.0,
                },
                ..Default::default()
            }),
            ..Default::default()
        },
        // PaintLayerScrollableArea::ScrollCornerAndResizerRect() falls
        // back to the pointer resizer when there is no scroll corner.
        ScrollbarPaintData {
            resizer_pointer_offset: Offset { x: 95.0, y: 65.0 },
            resizer_pointer_size: Size {
                width: 10.0,
                height: 15.0,
            },
            ..Default::default()
        },
    ] {
        fragment.paint.scrollbars = Some(Arc::new(scrollbars));
        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );
        assert!(node.overflow_controls_properties.is_some());
        assert!(node
            .cache
            .as_ref()
            .unwrap()
            .own_keys
            .iter()
            .any(|(_, key)| { key.role == PaintPropertyRole::OverflowControlsClip }));
    }
}

#[test]
fn scroll_translation_uses_position_and_child_paint_offset_uses_origin() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.has_source = true;
    fragment.paint.establishes_paint_state = true;
    fragment.paint.is_box_model_object = true;
    fragment.paint.is_layout_box = true;
    fragment.paint.scroll_offset = Offset { x: 7.0, y: 11.0 };
    fragment.paint.scroll_container = Some(ScrollContainerPaintData {
        compositor_element_id: Default::default(),
        scrollable_axes: [true, true],
        scroll_origin: Offset { x: 40.0, y: 30.0 },
        scroll_position: Offset { x: 47.0, y: 41.0 },
        background_needs_repaint_on_scroll: Some(false),
        prefers_non_composited_scrolling: Some(false),
        scroll_snap_type: Some(Default::default()),
        container_rect: Default::default(),
        scrolling_background_visual_rect: Default::default(),
        minimum_scroll_offset: Offset::default(),
        maximum_scroll_offset: Offset { x: 100.0, y: 80.0 },
        user_scrollable_horizontal: true,
        user_scrollable_vertical: true,
        scrolling_background_client_id: 0,
        scrolling_background_client_invalidation_reason: None,
        scrolling_background_client_is_cacheable: true,
        scrolling_background_client_is_just_created: std::cell::Cell::new(false),
    });

    let mut walk = PrePaintTreeWalk::default();
    let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
        &fragment,
        None,
        false,
        PropertyTreeState::default(),
        None,
        0,
        true,
        true,
        Offset::default(),
        false,
        None,
        false,
        None,
        None,
        false,
        false,
    );
    let translation = paint_artifact::property_cell::with_access(|access| {
        let matrix = &node.contents_properties.nodes.transform.state(access).matrix;
        (matrix.values[12], matrix.values[13])
    });
    assert_eq!(translation, (-47.0, -41.0));

    let child_context = &node.cache.as_ref().unwrap().children;
    assert_eq!(child_context.paint_offset, Offset { x: 40.0, y: 30.0 });
    let mut child = FragmentPaintData::default();
    child.offset = Offset { x: 5.0, y: 6.0 };
    let geometry = ResolveFragmentGeometry(
        &child,
        child.offset,
        child_context.paint_offset,
        Offset::default(),
    );
    assert_eq!(geometry.paint_offset, Offset { x: 45.0, y: 36.0 });
    assert_eq!(
        (
            geometry.paint_offset.x + translation.0,
            geometry.paint_offset.y + translation.1,
        ),
        (-2.0, -5.0)
    );
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn scroll_node_uses_source_composited_scrolling_preference() {
    fn build(
        prefers_non_composited: bool,
        force_preferred: bool,
    ) -> Box<PaintTreeNode<'static>> {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_box = true;
        fragment.paint.should_clip_overflow_along_either_axis = true;
        fragment.paint.should_clip_overflow_along_both_axes = true;
        fragment.paint.overflow_x = Overflow::kAuto;
        fragment.paint.overflow_y = Overflow::kAuto;
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.paint.scroll_size = Size {
            width: 200.0,
            height: 160.0,
        };
        fragment.paint.scroll_container =
            Some(layout::result::ScrollContainerPaintData {
                compositor_element_id: Default::default(),
                scrollable_axes: [true, true],
                scroll_origin: Offset::default(),
                scroll_position: fragment.paint.ScrollOffset(),
                background_needs_repaint_on_scroll: Some(false),
                prefers_non_composited_scrolling: Some(prefers_non_composited),
                scroll_snap_type: Some(Default::default()),
                container_rect: Default::default(),
                scrolling_background_visual_rect: Default::default(),
                minimum_scroll_offset: Offset::default(),
                maximum_scroll_offset: Offset { x: 100.0, y: 80.0 },
                user_scrollable_horizontal: true,
                user_scrollable_vertical: true,
                scrolling_background_client_id: 0,
                scrolling_background_client_invalidation_reason: Some(
                    foundation::PaintInvalidationReason::kNone,
                ),
                scrolling_background_client_is_cacheable: true,
                scrolling_background_client_is_just_created: std::cell::Cell::new(false),
            });

        let mut walk = PrePaintTreeWalk::default();
        Box::new(FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        ))
    }

    let not_preferred = build(true, false);
    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            not_preferred
                .contents_properties
                .nodes
                .nearest_scroll()
                .expect("scroll node").state(access)
                .compositor
                .composited_scrolling_preference,
            paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::NotPreferred
        );
    });

    let preferred = build(true, true);
    paint_artifact::property_cell::with_access(|access| {
        assert_eq!(
            preferred
                .contents_properties
                .nodes
                .nearest_scroll()
                .expect("scroll node").state(access)
                .compositor
                .composited_scrolling_preference,
            paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::Preferred
        );
    });
}

#[test]
fn clip_shapes_resolve_percentages_and_polygon_rounding() {
    let circle = ClipPathPaint {
        circle: Some(ClipPathCircle {
            center_x: ClipPathLength {
                pixels: 0.0,
                percentage: 50.0,
            },
            center_y: ClipPathLength {
                pixels: 0.0,
                percentage: 50.0,
            },
            radius: ClipPathShapeRadius {
                kind: ClipPathRadiusKind::kValue,
                value: ClipPathLength {
                    pixels: 0.0,
                    percentage: 25.0,
                },
            },
        }),
        ..ClipPathPaint::default()
    };
    let mut path = Vec::new();
    let bounds = ResolveClipPath(
        &circle,
        Offset { x: 10.0, y: 20.0 },
        Size {
            width: 100.0,
            height: 100.0,
        },
        1.0,
        &mut path,
    );
    assert_eq!(
        bounds,
        PaintRect {
            x: 35.0,
            y: 45.0,
            width: 50.0,
            height: 50.0
        }
    );
    assert_eq!(
        path.iter()
            .filter(|command| command.verb == PaintPathVerb::kConicTo)
            .count(),
        4
    );

    let mut polygon = ClipPathPaint {
        polygon_rounding_radius: Some(ClipPathLength {
            pixels: 10.0,
            percentage: 0.0,
        }),
        ..ClipPathPaint::default()
    };
    polygon.commands = [
        (PaintPathVerb::kMoveTo, Offset { x: 0.0, y: 0.0 }),
        (PaintPathVerb::kLineTo, Offset { x: 100.0, y: 0.0 }),
        (PaintPathVerb::kLineTo, Offset { x: 100.0, y: 100.0 }),
        (PaintPathVerb::kLineTo, Offset { x: 0.0, y: 100.0 }),
    ]
    .into_iter()
    .map(|(verb, point)| PaintPathCommand {
        verb,
        point,
        ..PaintPathCommand::default()
    })
    .chain([PaintPathCommand {
        verb: PaintPathVerb::kClose,
        ..PaintPathCommand::default()
    }])
    .collect();
    path.clear();
    ResolveClipPath(
        &polygon,
        Offset::default(),
        Size {
            width: 100.0,
            height: 100.0,
        },
        1.0,
        &mut path,
    );
    assert_eq!(path[0].point, Offset { x: 0.0, y: 50.0 });
    assert_eq!(
        path.iter()
            .filter(|command| command.verb == PaintPathVerb::kConicTo)
            .count(),
        4
    );
}

#[test]
#[ignore = "TODO(LB-fixture): needs a live source style"]
fn svg_bitmap_mask_retains_orientation_and_no_clip_painting_area() {
    let mut fragment = FragmentPaintData::default();
    fragment.paint.source_kind = NodeKind::kSvgShape;
    fragment.paint.svg_shape = Some(Arc::new(SvgShapeData {
        geometry: SvgShapeGeometry::kRectangle,
        bounds_offset: Offset { x: 3.0, y: 4.0 },
        bounds_width: 10.0,
        bounds_height: 20.0,
        ..SvgShapeData::default()
    }));
    fragment.paint.ink_overflow = Some(FragmentPaintRect {
        offset: Offset { x: 1.0, y: 2.0 },
        size: Size {
            width: 30.0,
            height: 40.0,
        },
    });
    fragment.resources = Some(Arc::new(PaintResources {
        fonts: Default::default(),
        font_outlines: None,
        images: vec![image_resource::PaintImage {
            id: 9,
            width: 2,
            height: 1,
            orientation: image_resource::ImageOrientation::kRotate90,
            content: image_resource::PaintImageContent::bitmap(vec![255_u8; 2 * 1 * 4]),
            ..Default::default()
        }].into(),
        canvases: Default::default(),
        device_pixel_ratio: 1.0,
        preferred_color_scheme: 0,
        layout_zoom_factor: 1.0,
        base_background_color: Default::default(),
        paints_opaque_base_background: false,
        should_clear_document_background: true,
        viewport: None,
    }));
    let layer = PaintMaskLayer {
        image_state: PaintMaskImageState::kReady,
        image: BackgroundImageLayer {
            resource_id: 9,
            origin: BackgroundBox::kFillBox,
            clip: BackgroundBox::kNoClip,
            ..BackgroundImageLayer::default()
        },
        ..PaintMaskLayer::default()
    };

    let resolved = ResolveMaskLayers(
        &fragment,
        fragment.resources.as_deref(),
        Offset { x: 10.0, y: 20.0 },
        1.0,
        &[layer],
    );
    assert_eq!(resolved.len(), 1);
    assert_eq!(
        resolved[0].image_orientation,
        image_resource::ImageOrientation::kRotate90
    );
    assert_eq!(
        resolved[0].source_rect,
        PaintRect {
            width: 1.0,
            height: 2.0,
            ..PaintRect::default()
        }
    );
    assert!(!resolved[0].has_clip);
    assert_eq!(
        resolved[0].clip_rect,
        PaintRect {
            x: 11.0,
            y: 22.0,
            width: 30.0,
            height: 40.0,
        }
    );
}

#[test]
fn generated_mask_image_retains_its_tile_as_the_classifier_source_rect() {
    let mut fragment = FragmentPaintData::default();
    fragment.size = Size {
        width: 40.0,
        height: 30.0,
    };
    let layer = PaintMaskLayer {
        image: BackgroundImageLayer {
            shader: Some(Arc::new(PaintShader {
                stops: vec![
                    PaintColorStop {
                        offset: 0.0,
                        ..Default::default()
                    },
                    PaintColorStop {
                        offset: 1.0,
                        ..Default::default()
                    },
                ],
                ..PaintShader::default()
            })),
            can_render: true,
            ..BackgroundImageLayer::default()
        },
        ..PaintMaskLayer::default()
    };

    let resolved = ResolveMaskLayers(
        &fragment,
        fragment.resources.as_deref(),
        Offset::default(),
        1.0,
        &[layer],
    );
    assert_eq!(resolved.len(), 1);
    assert!(resolved[0].paint_shader.is_some());
    assert_eq!(resolved[0].source_rect.width, resolved[0].tile_rect.width);
    assert_eq!(resolved[0].source_rect.height, resolved[0].tile_rect.height);
    assert!(resolved[0].source_rect.width > 0.0);
    assert!(resolved[0].source_rect.height > 0.0);
}

#[test]
fn css_mask_clip_is_pixel_snapped_in_property_space() {
    let mut fragment = FragmentPaintData::default();
    fragment.size = Size {
        width: 160.0,
        height: 28.0,
    };
    let layer = PaintMaskLayer {
        image_state: PaintMaskImageState::kInvalid,
        image: BackgroundImageLayer {
            origin: BackgroundBox::kBorderBox,
            clip: BackgroundBox::kBorderBox,
            ..BackgroundImageLayer::default()
        },
        ..PaintMaskLayer::default()
    };

    let resolved = ResolveMaskLayers(
        &fragment,
        fragment.resources.as_deref(),
        Offset {
            x: 534.328125,
            y: 145.4375,
        },
        1.0,
        &[layer],
    );

    assert_eq!(
        resolved[0].clip_rect,
        PaintRect {
            x: 534.0,
            y: 145.0,
            width: 160.0,
            height: 28.0,
        }
    );
}

#[test]
fn css_mask_property_clip_encloses_fractional_border_box() {
    assert_eq!(
        EnclosingMaskClipRect(PaintRect {
            x: 534.328125,
            y: 145.4375,
            width: 160.0,
            height: 28.0,
        }),
        PaintRect {
            x: 534.0,
            y: 145.0,
            width: 161.0,
            height: 29.0,
        }
    );
}

#[test]
fn css_no_clip_mask_uses_source_maximum_region_without_clipping() {
    let mut fragment = FragmentPaintData::default();
    fragment.size = Size {
        width: 100.0,
        height: 80.0,
    };
    fragment.paint.css_mask_bounding_box = Some(FragmentPaintRect {
        offset: Offset { x: -7.0, y: -9.0 },
        size: Size {
            width: 140.0,
            height: 120.0,
        },
    });
    let layer = PaintMaskLayer {
        image_state: PaintMaskImageState::kInvalid,
        image: BackgroundImageLayer {
            origin: BackgroundBox::kContentBox,
            clip: BackgroundBox::kNoClip,
            ..BackgroundImageLayer::default()
        },
        ..PaintMaskLayer::default()
    };

    let resolved = ResolveMaskLayers(
        &fragment,
        fragment.resources.as_deref(),
        Offset { x: 20.0, y: 30.0 },
        1.0,
        &[layer],
    );
    assert_eq!(resolved.len(), 1);
    assert!(!resolved[0].has_clip);
    assert_eq!(
        resolved[0].clip_rect,
        PaintRect {
            x: 13.0,
            y: 21.0,
            width: 140.0,
            height: 120.0,
        }
    );

    let mut node = PaintTreeNode::default();
    node.SetOwnedFragmentForTesting(&fragment);
    node.paint_offset = Offset { x: 20.0, y: 30.0 };
    node.mask_layers = resolved;
    assert_eq!(
        node.ResolvedMaskClipRect(),
        Some(PaintRect {
            x: 13.0,
            y: 21.0,
            width: 140.0,
            height: 120.0,
        })
    );
}

#[test]
fn fieldset_css_mask_uses_the_legend_contracted_border_box() {
    let mut fragment = FragmentPaintData::default();
    fragment.size = Size {
        width: 100.0,
        height: 80.0,
    };
    fragment.paint.fieldset = Some(Arc::new(FieldsetPaintData {
        border_outsets: paint_input_types::layout_input::Edges {
            top: 7.0,
            right: 4.0,
            bottom: 3.0,
            left: 6.0,
        },
        ..FieldsetPaintData::default()
    }));
    fragment.paint.border.top = 4.0;
    fragment.paint.border.right = 3.0;
    fragment.paint.border.bottom = 5.0;
    fragment.paint.border.left = 2.0;
    fragment.paint.padding.top = 8.0;
    fragment.paint.padding.right = 7.0;
    fragment.paint.padding.bottom = 9.0;
    fragment.paint.padding.left = 6.0;
    fragment.content_size = Size {
        width: 72.0,
        height: 44.0,
    };
    let layer = PaintMaskLayer {
        image_state: PaintMaskImageState::kInvalid,
        image: BackgroundImageLayer {
            origin: BackgroundBox::kBorderBox,
            clip: BackgroundBox::kContentBox,
            ..BackgroundImageLayer::default()
        },
        ..PaintMaskLayer::default()
    };

    let resolved = ResolveMaskLayers(
        &fragment,
        fragment.resources.as_deref(),
        Offset { x: 20.0, y: 30.0 },
        1.0,
        &[layer],
    );

    assert_eq!(resolved.len(), 1);
    assert_eq!(
        resolved[0].clip_rect,
        PaintRect {
            x: 34.0,
            y: 49.0,
            width: 72.0,
            height: 44.0,
        }
    );
}
