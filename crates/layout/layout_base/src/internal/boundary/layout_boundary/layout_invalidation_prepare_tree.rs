//! Chromium tree preparation owned by the invalidation package.
//!
//! This file is included at the reciprocal assembly boundary.  Keep the
//! coarse transaction and its distinct invalidation phases here so traces and
//! sampling profiles attribute preparation costs to `layout_invalidation`
//! instead of the generic source boundary.

use super::*;

// cpp: layoutng/internal/boundary/layout_boundary.cc:2648-2709
fn rebind_font(
    style: &StyleComputedStyle,
    parent: *const LayoutObject,
) -> *const StyleComputedStyle {
    let mut builder = ComputedStyleBuilder::from_style(style);
    let description = style.GetFontDescription();
    let mut resolved_font_size = f64::from(style.ComputedFontSize());
    if style.MathDepth() > 0 && !parent.is_null() {
        let parent_style = unsafe { &*parent }.StyleRef();
        let parent_font = parent_style.GetFont();
        if !parent_font.is_null() {
            let parent_depth = parent_style.MathDepth() as i32;
            let mut scale = 1.0;
            let math_depth = style.MathDepth() as i32;
            if math_depth > parent_depth {
                let mut script_scale = 0.71;
                let mut script_script_scale = script_scale * script_scale;
                let data = unsafe { &*parent_font }.PrimaryFont();
                if !data.is_null() {
                    let face = unsafe { &*data }.PlatformData().GetHarfBuzzFace();
                    script_scale = OpenTypeMathSupport::MathConstant(
                        face,
                        MathConstants::kScriptPercentScaleDown,
                    )
                    .map(|value| value as f64)
                    .unwrap_or(script_scale);
                    if !(script_scale > 0.0) {
                        script_scale = 0.71;
                    }
                    script_script_scale = OpenTypeMathSupport::MathConstant(
                        face,
                        MathConstants::kScriptScriptPercentScaleDown,
                    )
                    .map(|value| value as f64)
                    .unwrap_or(script_script_scale);
                    if !(script_script_scale > 0.0) {
                        script_script_scale = script_scale * script_scale;
                    }
                }
                let scale_for_depth = |depth: i32| {
                    if depth <= 0 {
                        1.0
                    } else if depth == 1 {
                        script_scale
                    } else {
                        script_script_scale * 0.71_f64.powi(depth - 2)
                    }
                };
                scale = scale_for_depth(math_depth) / scale_for_depth(parent_depth);
            }
            resolved_font_size = parent_style.ComputedFontSize() as f64 * scale;
        }
    }
    let mut families = Vec::new();
    let mut family: *const font_engine::description::FontFamily = description.Family();
    while !family.is_null() && !unsafe { &*family }.FamilyName().IsNull() {
        let current = unsafe { &*family };
        families.push(current.FamilyName().Utf8());
        family = current.Next();
    }
    let language = description.LocaleOrDefault().Ascii();
    let mut request = FontRequest::new_auto(
        resolved_font_size,
        f64::from(description.LetterSpacing()),
        f64::from(description.WordSpacing()),
        PublicWritingMode(builder.GetWritingMode()),
        &language,
        &families,
        description.Weight().RawValue() as f64 / 4.0,
        description.Style().RawValue() >= 14 * 4,
        builder.ComputeFontOrientation(),
    )
    .WithBaseDescription(description);
    request.specified_size = resolved_font_size / f64::from(style.EffectiveZoom());
    let font = unsafe { &mut *CurrentFontResolver() }.Resolve(&request);
    builder.SetFont(Member::from_ptr(font));
    builder.TakeStyle()
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:2607-2647
// cpp: layoutng/internal/boundary/layout_boundary.cc:2710-2752
/// The font binding the builder recorded for an attached object: the Font
/// last resolved for it and whether its style kept that binding since.
fn bound_font(object: &LayoutObject) -> (*mut font_engine::description::Font, bool) {
    object.Attachment().map_or((std::ptr::null_mut(), false), |attachment| {
        (attachment.bound_font.Get(), attachment.font_binding_clean)
    })
}

fn record_bound_font(object: &mut LayoutObject) -> *mut font_engine::description::Font {
    let resolved_font = object.StyleRef().GetFont() as *mut font_engine::description::Font;
    let attachment = object.AttachmentMut();
    attachment.bound_font = Member::from_ptr(resolved_font);
    attachment.font_binding_clean = true;
    resolved_font
}

/// The LayoutObject of a LayoutText's Text::parentNode (the LayoutTreeBuilder
/// parent): the nearest ancestor that is not an anonymous wrapper.
fn text_layout_parent(text: &LayoutObject) -> *mut LayoutObject {
    let mut parent = text.Parent();
    while let Some(current) = unsafe { parent.as_ref() } {
        if !current.IsAnonymous() {
            return parent;
        }
        parent = current.Parent();
    }
    std::ptr::null_mut()
}

/// Text::RecalcTextStyle (core/dom/text.cc) gives a Text node's LayoutText its
/// layout parent's style. LayoutBR and LayoutWordBreak are LayoutText
/// subclasses created for elements (<br>, <wbr>): LayoutTreeBuilderForElement
/// gives them the element's own ComputedStyle (e.g. clear), which must
/// survive font rebinding like any element's.
fn IsTextNodeObject(object: &LayoutObject) -> bool {
    object.IsText() && object.SourceKind() == Some(NodeKind::kText)
}

#[inline(never)]
fn rebind_targeted_font(object: *mut LayoutObject) -> bool {
    let current = unsafe { &mut *object };
    debug_assert!(current.Attachment().is_some());
    let (previous_font, binding_clean) = bound_font(current);
    // The style update already carried the element's bound platform Font
    // over (an unchanged font request; see FontRequestInputsEqual and
    // PreservePaintOnlyFontBinding): the binding is current, so neither a
    // re-resolution nor a kFontsChanged layout is due. Any layout the style
    // change itself needs was marked by LayoutObject::SetStyle.
    if !IsTextNodeObject(current)
        && binding_clean
        && current.AttachedFirstLineStyle().is_null()
        && !previous_font.is_null()
        && current.StyleRef().GetFont() as *mut font_engine::description::Font == previous_font
    {
        return false;
    }
    if IsTextNodeObject(current) {
        let logical_parent = text_layout_parent(current);
        if !logical_parent.is_null() {
            let layout_parent = unsafe { &mut *logical_parent };
            let style = if layout_parent.IsInitialLetterBox() {
                InitialLetterTextStyle(layout_parent)
            } else {
                layout_parent.StyleRef() as *const StyleComputedStyle
            };
            let actual_parent = current.Parent();
            let object_style =
                if !actual_parent.is_null() && unsafe { &*actual_parent }.IsLayoutTextCombine() {
                    unsafe { &*actual_parent }.StyleRef() as *const StyleComputedStyle
                } else {
                    style
                };
            current.SetStyleWithChanges(object_style, ApplyStyleChanges::kNo);
            let text = unsafe { &mut *To::<LayoutText>(object) };
            text.InvalidateInlineItems();
            text.SetNeedsCollectInlines();
            text.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                &raw const kFontsChanged,
            );
        }
    } else {
        rebind_element_fonts(current);
    }
    record_bound_font(current) != previous_font
}

/// Rebind an attached element's style, and its ::first-line style, to the
/// resolved platform Font.
fn rebind_element_fonts(current: &mut LayoutObject) {
    let style = rebind_font(current.StyleRef(), current.Parent());
    current.SetStyleWithChanges(style, ApplyStyleChanges::kNo);
    let first_line_style = current.AttachedFirstLineStyle();
    if !first_line_style.is_null() {
        let rebound = rebind_font(unsafe { &*first_line_style }, current.Parent());
        current.AttachmentMut().first_line_style = Member::from_ptr(rebound.cast_mut());
    }
    current.SetNeedsLayoutAndIntrinsicWidthsRecalc(&raw const kFontsChanged);
}

#[inline(never)]
fn rebind_fonts_from_constraint_space(root: &mut LayoutObject, only_dirty: bool) {
    let mut rebound = std::collections::HashSet::new();
    let root_ptr: *mut LayoutObject = root;
    let mut object = root_ptr;
    while !object.is_null() {
        let current = unsafe { &mut *object };
        // A new font environment invalidates the old shaping generation, even
        // when CSS and text are unchanged. Previous InlineItems refer to their
        // LayoutObject's current style, so rebinding first would make an old
        // fallback result appear reusable with the newly loaded face.
        // Blink invalidates these results through FontSelector's version.
        if !only_dirty {
            let flow = DynamicTo::<LayoutBlockFlow>(object);
            if !flow.is_null() {
                unsafe { &mut *flow }.ClearInlineNodeData();
            }
        }
        // Attached objects carry the builder's font binding; anonymous
        // objects take their parent's Font.
        let attached = current.Attachment().is_some();
        let (previous_font, binding_clean) = bound_font(current);
        // A parent's resolved font can change even when the child's source
        // style is unchanged (for example relative MathML font sizes).
        let inherited_font_changed = rebound.contains(&current.Parent());
        if only_dirty && attached && binding_clean && !inherited_font_changed {
            object = current.NextInPreOrder(root_ptr);
            continue;
        }
        if !attached {
            let parent = current.Parent();
            if !parent.is_null() {
                let style = if current.IsLayoutTextCombine() {
                    rebind_font(current.StyleRef(), parent)
                } else {
                    let font = unsafe { &*parent }.StyleRef().GetFont();
                    if font.is_null() || (only_dirty && current.StyleRef().GetFont() == font) {
                        std::ptr::null()
                    } else {
                        let mut builder = ComputedStyleBuilder::from_style(current.StyleRef());
                        builder.SetFont(Member::from_ptr(font));
                        builder.TakeStyle()
                    }
                };
                if !style.is_null() {
                    current.SetStyleWithChanges(style, ApplyStyleChanges::kNo);
                    current.SetNeedsLayoutAndIntrinsicWidthsRecalc(&raw const kFontsChanged);
                    rebound.insert(object);
                }
            }
        } else if IsTextNodeObject(current) {
            let logical_parent = text_layout_parent(current);
            if !logical_parent.is_null() {
                let layout_parent = unsafe { &mut *logical_parent };
                let style = if layout_parent.IsInitialLetterBox() {
                    InitialLetterTextStyle(layout_parent)
                } else {
                    layout_parent.StyleRef() as *const StyleComputedStyle
                };
                let actual_parent = current.Parent();
                let object_style = if !actual_parent.is_null()
                    && unsafe { &*actual_parent }.IsLayoutTextCombine()
                {
                    unsafe { &*actual_parent }.StyleRef() as *const StyleComputedStyle
                } else {
                    style
                };
                current.SetStyleWithChanges(object_style, ApplyStyleChanges::kNo);
                let text = To::<LayoutText>(object);
                let text = unsafe { &mut *text };
                text.InvalidateInlineItems();
                text.SetNeedsCollectInlines();
                // Font completion also changes glyph paint even when the
                // text and its geometry are unchanged (LayoutText font updates).
                text.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                    &raw const kFontsChanged,
                );
            }
        } else {
            rebind_element_fonts(current);
        }
        if attached {
            // A dirty source node can change width/height while retaining its
            // exact resolved font request. Propagate typography only when the
            // actual binding changes; the node's own layout/style dirtiness
            // and text invalidation remain intact.
            if record_bound_font(current) != previous_font {
                rebound.insert(object);
            }
        }
        object = current.NextInPreOrder(root_ptr);
    }
    object = root_ptr;
    while !object.is_null() {
        let current = unsafe { &mut *object };
        if current.Attachment().is_none() {
            // The attached object this anonymous object was created for.
            let mut owner_object = current.Parent();
            while let Some(owner) = unsafe { owner_object.as_ref() } {
                if owner.Attachment().is_some() {
                    break;
                }
                owner_object = owner.Parent();
            }
            if !owner_object.is_null() {
                let font = unsafe { &*owner_object }.StyleRef().GetFont();
                if !font.is_null() && (!only_dirty || current.StyleRef().GetFont() != font) {
                    let mut builder = ComputedStyleBuilder::from_style(current.StyleRef());
                    builder.SetFont(Member::from_ptr(font));
                    current.SetStyleWithChanges(builder.TakeStyle(), ApplyStyleChanges::kNo);
                    current.SetNeedsLayoutAndIntrinsicWidthsRecalc(&raw const kFontsChanged);
                }
            }
        }
        object = current.NextInPreOrder(root_ptr);
    }
    object = root_ptr;
    while !object.is_null() {
        let current = unsafe { &*object };
        let text = DynamicTo::<LayoutText>(object);
        if !text.is_null() && (!only_dirty || rebound.contains(&object)) {
            unsafe { &mut *text }.TransformAndSecureOriginalText();
        }
        object = current.NextInPreOrder(root_ptr);
    }
}

/// The Document / Settings / LocalFrameView facts the frame's objects read
/// (LayoutObject::DocumentLayoutFacts), installed on the root from the
/// FrameLayoutState before layout.
// cpp: layoutng/internal/layout_node_metadata.cc:149-177
fn install_document_layout_facts(
    root: &mut LayoutObject,
    input: &FrameLayoutState,
    has_first_line_styles: bool,
) {
    // Host viewport inputs are CSS pixels. Chromium constraints and layout
    // objects use layout-zoom coordinates; convert once at this boundary,
    // independently of device scale, just like PrepareConstraints.
    let viewport = input.viewport.map(|mut viewport| {
        let scaled = |size: crate::internal::layout_input_types::IntSize| {
            crate::internal::layout_input_types::IntSize {
                width: (size.width as f64 * input.layout_zoom_factor).round() as i32,
                height: (size.height as f64 * input.layout_zoom_factor).round() as i32,
            }
        };
        viewport.size = scaled(viewport.size);
        viewport.root_scroller_visible_size = viewport.root_scroller_visible_size.map(scaled);
        viewport.transition_snapshot_size = viewport.transition_snapshot_size.map(scaled);
        viewport
    });
    let previous_viewport_defining_element = root
        .Attachment()
        .and_then(|attachment| attachment.document_facts.as_deref())
        .and_then(|facts| facts.viewport_defining_element);
    let viewport_defining_element = ViewportDefiningElement();
    root.AttachmentMut().document_facts = Some(Box::new(
        crate::internal::layout_object::DocumentLayoutFacts {
            compatibility_mode: input.compatibility_mode,
            printing: input.printing,
            should_print_backgrounds: input.should_print_backgrounds,
            should_apply_root_background_behavior: input.should_apply_root_background_behavior,
            paginated: input.fragmentainer_block_size.is_some(),
            fragmentainer_block_size: input.fragmentainer_block_size,
            vertical_scroll_enforced: input.vertical_scroll_enforced,
            fullscreen_element_blocks_layout_view_scroll: input
                .fullscreen_element_blocks_layout_view_scroll,
            device_pixel_ratio: input.device_pixel_ratio,
            canvas_draw_element_enabled: input.canvas_draw_element_enabled,
            prefer_non_composited_scrolling_enabled: input
                .prefer_non_composited_scrolling_enabled,
            viewport,
            media_panel_page: input.media_panel_page,
            minimum_font_physical_size: input.minimum_font_physical_size,
            scrollbar_theme: input.scrollbar_theme,
            control_theme: input.control_theme,
            text_theme: input.theme.text,
            raster_inducing_scroll: input.raster_inducing_scroll,
            has_first_line_styles,
            viewport_defining_element,
            prepared: true,
        },
    ));
    if previous_viewport_defining_element != viewport_defining_element {
        // The former and new propagated owners change clipping and
        // scrollable-area ownership even if their styles are unchanged.
        // Their UpdateFromStyle reads Document::ViewportDefiningElement()
        // (LayoutBlock::AllowsNonVisibleOverflow, layout_block.cc), so it
        // runs after the new facts are installed; with the previous facts
        // a body whose overflow propagates to the viewport stayed a scroll
        // container (and a formatting-context root) after the first load.
        let document_element = DocumentElement().map(|element| element.Handle());
        for node in [
            document_element,
            previous_viewport_defining_element,
            viewport_defining_element,
        ]
        .into_iter()
        .flatten()
        {
            let box_ = DynamicTo::<LayoutBox>(crate::internal::layout_object::LayoutObjectForNode(
                node,
            ));
            if let Some(box_) = unsafe { box_.as_mut() } {
                // Source: core/css/style_engine.cc:4253-4266. Chromium forces
                // a full SetStyle so StyleDidChange re-runs UpdateFromStyle
                // (HasNonVisibleOverflow) AND updates the PaintLayer and its
                // PaintLayerScrollableArea. Only re-running UpdateFromStyle
                // flipped IsScrollContainer() without creating the area,
                // which NeedsScrollAndScrollTranslation CHECKs
                // (paint_property_tree_builder.cc:515-516).
                box_.ReapplyStyleForViewportDefiningElementChange();
                box_.SetNeedsLayoutAndIntrinsicWidthsRecalc(&raw const kStyleChange);
            }
        }
    }
}

/// Document::documentElement under the Document lease (an HTML document's
/// <html>; the viewport-defining candidate).
fn DocumentElement() -> Option<dom_node::LiveNode<'static>> {
    let document = crate::layout_engine::document_lease::LeasedDocument()?;
    let mut child = document.LiveNodeAt(document.Root()).firstChild();
    while let Some(node) = child {
        if node.IsElementNode() {
            return node.IsHTMLElement("html").then_some(node);
        }
        child = node.nextSibling();
    }
    None
}

/// Document::ViewportDefiningElement (core/dom/document.cc): the document
/// element, or its <body> when the root's overflow is visible along both
/// axes and neither applies containment, so the body's overflow propagates
/// to the viewport.
fn ViewportDefiningElement() -> Option<dom_node::Node> {
    let root_element = DocumentElement()?;
    let mut child = root_element.firstChild();
    let mut body = None;
    while let Some(node) = child {
        if node.IsHTMLElement("body") {
            body = Some(node);
            break;
        }
        child = node.nextSibling();
    }
    if let Some(body) = body {
        let root_object = crate::internal::layout_object::LayoutObjectFromNode(root_element);
        let body_object = crate::internal::layout_object::LayoutObjectFromNode(body);
        if let (Some(root_object), Some(body_object)) =
            (unsafe { root_object.as_ref() }, unsafe { body_object.as_ref() })
        {
            if root_object.StyleRef().IsOverflowVisibleAlongBothAxes()
                && !root_object.ShouldApplyAnyContainment()
                && !body_object.ShouldApplyAnyContainment()
            {
                return Some(body.Handle());
            }
        }
    }
    Some(root_element.Handle())
}

#[inline(never)]
pub(super) fn prepare_layout_object_tree(
    root: &mut LayoutObject,
    space: &FrameLayoutState,
    layout_space: &LayoutConstraintSpace,
    reuse_prepared_fonts: bool,
    relations_dirty: bool,
    shape_image_inputs_dirty: bool,
    document_image_container_dirty: bool,
    targeted_font_objects: Option<&[*mut LayoutObject]>,
) {
    if !root.Parent().is_null() {
        panic!("Layout input must reference the tree root");
    }
    if root.Attachment().is_none() {
        panic!("Layout root must be attached by the LayoutTreeBuilder");
    }

    if space.printing {
        let view = DynamicTo::<LayoutView>(root as *mut LayoutObject);
        if view.is_null() {
            panic!("Print layout root must be a LayoutView");
        }
        unsafe { &mut *view }.SetInitialContainingBlockSizeForPrinting(ToPhysicalSize(
            layout_space.AvailableSize(),
            layout_space.GetWritingMode(),
        ));
    }
    {
        let _phase = crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::RebindFonts);
        if reuse_prepared_fonts {
            if let Some(objects) = targeted_font_objects {
                let font_changed = objects.iter().copied().any(rebind_targeted_font);
                if font_changed {
                    // A changed inherited binding can affect descendants and
                    // anonymous owners outside the targeted style update. The
                    // rare font-changing path takes the complete Chromium
                    // invalidation walk; ordinary geometry styles stay local.
                    rebind_fonts_from_constraint_space(root, false);
                }
            } else {
                rebind_fonts_from_constraint_space(root, true);
            }
        } else {
            rebind_fonts_from_constraint_space(root, false);
        }
    }

    let root_ptr: *mut LayoutObject = root;
    let has_first_line_styles = if relations_dirty {
        let mut has_first_line_styles = false;
        let mut object = root_ptr;
        while !object.is_null() {
            let current = unsafe { &*object };
            has_first_line_styles |= !current.AttachedFirstLineStyle().is_null();
            object = current.NextInPreOrder(root_ptr);
        }
        has_first_line_styles
    } else {
        root.DocumentLayoutFacts().has_first_line_styles
    };
    if relations_dirty || shape_image_inputs_dirty || document_image_container_dirty {
        let _phase =
            crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::RefreshImageInputs);
        let mut object = root_ptr;
        while !object.is_null() {
            let current = unsafe { &*object };
            if relations_dirty || shape_image_inputs_dirty {
                let box_ptr = DynamicTo::<LayoutBox>(object);
                if !box_ptr.is_null() {
                    let shape = ShapeOutsideInfo::Info(unsafe { &*box_ptr });
                    if !shape.is_null() {
                        unsafe { &mut *shape }.MarkShapeAsDirty();
                        // ShapeOutsideInfo observes decoded image content.
                        // Chromium invalidates it when that resource changes;
                        // an unrelated viewport constraint update retains it.
                        unsafe { &mut *box_ptr }
                            .SetNeedsLayoutAndIntrinsicWidthsRecalc(&raw const kStyleChange);
                    }
                }
            }
            // The SVG root's node_ identity (Blink's Node*), read without a
            // lease.
            let node = current.DOMNodeHandle().map(dom_node::Node::Id);
            let next = current.NextInPreOrder(root_ptr);
            if (relations_dirty || document_image_container_dirty) && current.IsSVGRoot() {
                let size = space
                    .document_image_container
                    .filter(|container| node == Some(container.root_node_id))
                    .map_or(PhysicalSize::default(), |container| {
                        PhysicalSize::new(
                            LayoutUnit::from_f64(container.size.width),
                            LayoutUnit::from_f64(container.size.height),
                        )
                    });
                let algorithms = LayoutPassScope::Algorithms();
                let set_container = unsafe { &*algorithms }
                    .svg_support
                    .set_root_container_size
                    .expect("SVG layout module has a root container setter");
                set_container(unsafe { &mut *object }, size);
                let scale = space
                    .document_image_container
                    .filter(|container| node == Some(container.root_node_id))
                    .map_or([1.0, 1.0], |container| container.scale);
                unsafe { &*algorithms }
                    .svg_support
                    .set_root_container_scale
                    .expect("SVG layout module has a root container-scale setter")(
                    unsafe { &mut *object },
                    gfx::Vector2dF::new(scale[0], scale[1]),
                );
            }
            object = next;
        }
    }
    install_document_layout_facts(unsafe { &mut *root_ptr }, space, has_first_line_styles);
    // PaintLayer::StyleDidChange normally sees live Document/Frame settings.
    // This extracted boundary installs their immutable equivalents only above,
    // so replay any scrollable-area style lifecycle deferred during object
    // construction before layout starts.
    {
        let mut object = root_ptr;
        while !object.is_null() {
            let current = unsafe { &*object };
            let box_ = DynamicTo::<LayoutBox>(object);
            if !box_.is_null() {
                let area = unsafe { &*box_ }.GetScrollableArea();
                if !area.is_null() {
                    unsafe { &mut *area }.RunPendingUpdateAfterStyleChange();
                }
            }
            object = current.NextInPreOrder(root_ptr);
        }
    }
    if relations_dirty {
        let _phase = crate::layout_invalidation::trace_span(
            crate::layout_invalidation::TracePhase::PrepareInlineFragments,
        );
        let mut object = root_ptr;
        while !object.is_null() {
            let current = unsafe { &*object };
            let layout_inline = DynamicTo::<LayoutInline>(object);
            // GetNode is non-null exactly for non-anonymous objects.
            if !layout_inline.is_null() && !current.IsAnonymous() {
                let style = current.StyleRef();
                let first_line_style = current.FirstLineStyleRef();
                let needs_fragment = ComputedStyleRequiresPaintBackedInlineFragment(style)
                    || (!std::ptr::eq(style, first_line_style)
                        && ComputedStyleRequiresPaintBackedInlineFragment(first_line_style));
                if needs_fragment {
                    let layout_inline = unsafe { &mut *layout_inline };
                    layout_inline.SetIsInLayoutNGInlineFormattingContext(true);
                    layout_inline.SetShouldCreateBoxFragmentDefault();
                }
            }
            object = current.NextInPreOrder(root_ptr);
        }
    }
}
