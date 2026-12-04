//! Targeted LayoutObject::SetStyle transaction.
//!
//! The public LayoutObjectTree entry remains in the translated core API, while
//! validation, inherited-text expansion, and mutation are owned here so the
//! existing `layout_invalidation.NodeInput` interval and sampling stack agree.

use super::*;
use layout_style::style::computed_style_base::ComputedStyleBase;

/// One admitted restyle of a retained source LayoutObject.
enum NodeInputRestyle {
    /// cpp: core/dom/element.cc Element::RecalcOwnStyle and
    /// core/dom/text.cc Text::RecalcTextStyle -> LayoutObject::SetStyle
    /// (core/layout/layout_object.cc:2991-3030). The same LayoutObject and
    /// attachment take the new ComputedStyle in place; `field_diff` is the
    /// one `FieldInvalidationDiff` of this style replacement and drives the
    /// layout, font-retention and paint decisions.
    InPlace {
        style: Arc<ComputedStyle>,
        resources: Arc<StyleResourceData>,
        field_diff: u64,
    },
    /// The attachment inputs changed together with the style: the general
    /// retained-object update (`create_managed_object`) owns it.
    Update {
        parent: *mut LayoutObject,
        input: AttachmentInput,
    },
}

/// Whether a retained record can take a restyle through
/// `restyle_in_place`. Image/video objects keep the general path because
/// ImageLoader/HTMLMediaElement state is refreshed there.
#[inline(always)]
fn in_place_restyle_admitted(
    storage: &LayoutObjectTreeStorage,
    record: &ManagedObject,
    new_style: *const StyleComputedStyle,
) -> bool {
    let object = unsafe { &*record.object };
    !new_style.is_null()
        && !record.effective_computed_style.is_null()
        && !record.input.style_generated
        && record.input.first_line_style.is_none()
        && !storage.reattach.contains(&record.input.id)
        && !object.WasDestroyedForTreeUpdate()
        && !object.IsLayoutImage()
        && !object.IsVideo()
}

#[inline(never)]
pub(super) fn update_node_input(
    tree: &mut LayoutObjectTree,
    id: u64,
    style: ComputedStyle,
) -> Option<NodeInputUpdate> {
    let _heap = LayoutHeapScope::new();
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating);
    let keys = storage.InputKeys(id).to_vec();
    if keys.is_empty() {
        return None;
    }
    // Sub-phase attribution of this targeted SetStyle transaction: input
    // admission (validation, no mutation), then in-place application.
    let admission_trace =
        browser_tracing::span("layout", "layout_invalidation.NodeInput.Admission");
    // cpp: core/layout/layout_object.cc:2991-2995 (LayoutObject::SetStyle).
    // Element::RecalcOwnStyle hands every LayoutObject of the element the
    // same ComputedStyle, and Text::RecalcTextStyle gives its LayoutText the
    // parent's style; neither copies it. The boundary's envelope becomes this
    // restyle's one owner (moved, not cloned) and its resource projection is
    // built once and shared with every retained input.
    let new_style: *const StyleComputedStyle = style.style;
    let shared_style = Arc::new(style);
    let shared_resources = Arc::new(StyleResourceData::FromLegacyInput(&shared_style));
    let mut inputs: Vec<(InputKey, NodeInputRestyle, NodeInputObjectUpdate)> = Vec::new();
    let has_first_line_styles = unsafe { storage.root.Get().as_ref() }
        .is_some_and(|root| root.DocumentLayoutFacts().has_first_line_styles);
    // Form controls rebuild their UA parts through the attachment
    // transaction.
    let form_control = crate::layout_engine::document_lease::LeasedDocument()
        .and_then(|document| document.FindNodeById(id).map(|index| document.LiveNodeAt(index)))
        .is_some_and(|node| node.IsFormControlElement());
    if has_first_line_styles || form_control {
        return None;
    }
    for key in &keys {
        let record = &storage.managed[key];
        let identity = if record.input.kind == NodeKind::kText {
            ElementLayoutIdentity::default()
        } else {
            ElementLayoutIdentity::OfId(id)
        };
        if record.input.style_generated
            || record.input.first_line_style.is_some()
            || unsafe { &*record.object }.IsSVG()
            || unsafe { &*record.object }.WasDestroyedForTreeUpdate()
            || record.input.identity != identity
        {
            return None;
        }
        // Resource bindings remain with their owner. A resource completion may
        // refresh this exact input; SVG graph ownership remains resident.
        // Only a retained graph that differs from the restyle's needs an
        // envelope of its own.
        let retained_filter_graphs = &record.effective_style.paint.svg_filter_graphs;
        let shared_filter_graphs = &shared_style.paint.svg_filter_graphs;
        let (record_style, record_resources) = if Arc::ptr_eq(
            retained_filter_graphs,
            shared_filter_graphs,
        ) || (retained_filter_graphs.is_empty() && shared_filter_graphs.is_empty())
        {
            (Arc::clone(&shared_style), Arc::clone(&shared_resources))
        } else {
            let mut own_style = (*shared_style).clone();
            own_style.paint.svg_filter_graphs = Arc::clone(retained_filter_graphs);
            let own_style = Arc::new(own_style);
            let own_resources = Arc::new(StyleResourceData::FromLegacyInput(&own_style));
            (own_style, own_resources)
        };
        let restyle = if in_place_restyle_admitted(storage, record, new_style) {
            // The retained input already carries these attachment facts, so
            // it is the compatibility input; nothing is copied for it.
            if !LayoutObjectTreeStorage::StyleUpdateCompatible(
                record,
                record.parent,
                &record.input,
                &record_style,
            ) {
                return None;
            }
            let field_diff = ComputedStyleBase::FieldInvalidationDiff(
                unsafe { &*record.effective_computed_style },
                unsafe { &*new_style },
            );
            NodeInputRestyle::InPlace {
                style: record_style,
                resources: record_resources,
                field_diff,
            }
        } else {
            // The retained descriptor's scalar and text fields carry over; its
            // style envelope and resources are replaced (first-line inputs
            // were declined above).
            let input = AttachmentInput {
                id: record.input.id,
                kind: record.input.kind,
                style_generated: record.input.style_generated,
                computed_style: new_style,
                style: record_style,
                resources: record_resources,
                text: record.input.text.clone(),
                first_line_computed_style: record.input.first_line_computed_style,
                first_line_style: None,
                first_line_resources: None,
                identity,
            };
            if !LayoutObjectTreeStorage::StyleUpdateCompatible(
                record,
                record.parent,
                &input,
                &input.style,
            ) {
                return None;
            }
            NodeInputRestyle::Update {
                parent: record.parent,
                input,
            }
        };
        let image_resource_binding_changed = unsafe {
            match (
                record.effective_computed_style.as_ref(),
                new_style.as_ref(),
            ) {
                (Some(old), Some(new)) => {
                    layout_fragment_paint_input::StyleImageResourceBindingsChanged(old, new)
                }
                _ => false,
            }
        };
        if image_resource_binding_changed {
            unsafe { &mut *record.object }.SetShouldDoFullPaintInvalidationWithoutLayoutChange(
                foundation::PaintInvalidationReason::kImage,
            );
        }
        inputs.push((
            key.clone(),
            restyle,
            NodeInputObjectUpdate {
                object: record.object,
            },
        ));
    }
    // Source: core/dom/text.cc Text::RecalcTextStyle. A resident LayoutText is
    // restyled from its style parent even when StyleForText returned a distinct
    // inherited-equal ComputedStyle allocation. Use tree ownership, not address
    // identity between the old snapshots.
    let parents = keys
        .iter()
        .map(|key| storage.managed[key].object)
        .collect::<Vec<_>>();
    for parent in parents {
        for key in storage.ChildKeys(parent) {
            let record = &storage.managed[key];
            if record.input.kind == NodeKind::kText && !keys.contains(key) {
                if record.input.style_generated || record.input.first_line_style.is_some() {
                    return None;
                }
                let restyle = if in_place_restyle_admitted(storage, record, new_style)
                    && LayoutObjectTreeStorage::StyleUpdateCompatible(
                        record,
                        record.parent,
                        &record.input,
                        &shared_style,
                    ) {
                    NodeInputRestyle::InPlace {
                        style: Arc::clone(&shared_style),
                        resources: Arc::clone(&shared_resources),
                        field_diff: ComputedStyleBase::FieldInvalidationDiff(
                            unsafe { &*record.effective_computed_style },
                            unsafe { &*new_style },
                        ),
                    }
                } else {
                    let mut input = record.input.clone();
                    input.style = Arc::clone(&shared_style);
                    input.computed_style = new_style;
                    input.resources = Arc::clone(&shared_resources);
                    NodeInputRestyle::Update {
                        parent: record.parent,
                        input,
                    }
                };
                inputs.push((
                    key.clone(),
                    restyle,
                    NodeInputObjectUpdate {
                        object: record.object,
                    },
                ));
            }
        }
    }
    drop(admission_trace);
    let _apply_trace = browser_tracing::span("layout", "layout_invalidation.NodeInput.Apply");
    // Input comparisons and validation finish before any mutation. No sibling
    // topology or partial document transaction is exposed here.
    let mut objects = Vec::with_capacity(inputs.len());
    for (key, restyle, object) in inputs {
        objects.push(object);
        match restyle {
            NodeInputRestyle::InPlace {
                style,
                resources,
                field_diff,
            } => restyle_in_place(storage, &key, style, resources, field_diff),
            NodeInputRestyle::Update { parent, input } => {
                let record = storage.managed.remove(&key).unwrap();
                storage.pending.insert(key.clone(), record);
                let text_style = if input.kind == NodeKind::kText {
                    Arc::as_ptr(&input.style)
                } else {
                    std::ptr::null()
                };
                storage.CreateWithStyleOwner(
                    parent,
                    input.id,
                    input.kind,
                    &input.style,
                    input.text,
                    text_style,
                    key,
                    (&input.style, &input.resources),
                );
            }
        }
    }
    Some(NodeInputUpdate {
        objects,
        relations_changed: false,
    })
}

/// LayoutObject::SetStyle for a retained object whose node, kind, parent and
/// attachment inputs are unchanged (core/layout/layout_object.cc:2991-3030,
/// StyleDidChange at :3120-3290). Nothing is recreated: the retained input
/// takes the restyle's style owner, the LayoutObject takes the new
/// ComputedStyle, and the one field diff computed at admission decides
///   - needs layout (ComputedStyle::VisualInvalidationDiff layout stages, via
///     the projected `LayoutEquivalent` owner),
///   - whether the resolved Font is retained (FontBuilder keeps an unchanged
///     font description's Font, core/css/resolver/font_builder.cc), and
///   - SetStyle's own paint-invalidation / paint-property classification.
/// Identity, fragments and FragmentData sidecars stay resident.
#[inline(never)]
fn restyle_in_place(
    storage: &mut LayoutObjectTreeStorage,
    key: &InputKey,
    style: Arc<ComputedStyle>,
    resources: Arc<StyleResourceData>,
    field_diff: u64,
) {
    let fonts: *mut dyn FontResolver = &mut *storage.fonts;
    // SAFETY: `fonts` is boxed in this Storage and outlives the scope; the
    // scope only installs its pointer in the thread-local slot (as
    // create_managed_object does for a standalone update).
    let _font_scope = unsafe { FontResolverScope::new_from_raw(fonts) };
    let _factory_scope = LayoutObjectFactoryScope::new(&storage.factories);
    storage.stats.updated += 1;
    if storage.partial_index.is_some() {
        storage.attached_keys.push(key.clone());
    }
    let record = storage
        .managed
        .get_mut(key)
        .expect("admitted SetStyle key is resident");
    let object = record.object;
    let parent = record.parent;
    let kind = record.input.kind;
    let new_style = style.style;
    let old_style = record.effective_computed_style;

    // cpp: core/layout/layout_object.cc:3018-3020. One classification of this
    // replacement: the projected layout comparison reuses the admission's
    // FieldInvalidationDiff when it describes the same canonical pair.
    let layout_equivalent_to = |old: &ComputedStyle| {
        if old.style == old_style {
            old.LayoutEquivalentWithFieldDiff(&style, field_diff)
        } else {
            old.LayoutEquivalent(&style)
        }
    };
    let layout_equivalent = layout_equivalent_to(&*record.effective_style)
        && (Arc::ptr_eq(&record.input.style, &record.effective_style)
            || layout_equivalent_to(&*record.input.style));
    let previous: *const StyleComputedStyle = unsafe { &*object }.StyleRef();
    // A paint-only or geometry-only change keeps the element's font request:
    // retain its resolved platform Font instead of re-resolving it and
    // dirtying layout for kFontsChanged.
    let font_retained = layout_equivalent
        || (kind != NodeKind::kText
            && !unsafe { &*previous }.GetFont().is_null()
            && unsafe { record.input.computed_style.as_ref() }
                .is_some_and(|old| FontRequestInputsEqual(old, unsafe { &*new_style })));
    let layout_style = if font_retained {
        PreservePaintOnlyFontBinding(new_style, unsafe { &*previous })
    } else {
        new_style
    };

    // The retained input shares the restyle's canonical envelope owner; no
    // compacted copy or second resource projection is built.
    record.input.computed_style = new_style;
    record.input.style = Arc::clone(&style);
    record.input.resources = Arc::clone(&resources);
    record.effective_style = style;
    record.effective_computed_style = new_style;
    let roots = [
        record.input.computed_style,
        record.effective_computed_style,
        record.input.first_line_computed_style,
    ];
    RefreshInputStyleRoots(&mut record.input_style_roots, roots);

    let metadata_trace =
        browser_tracing::span("layout", "layout_invalidation.NodeInput.Metadata");
    {
        // Only the resource edges are replaced; a new font request leaves
        // the binding for RebindFonts.
        let attachment = unsafe { &mut *object }.AttachmentMut();
        attachment.style_resources = resources;
        if !font_retained {
            attachment.font_binding_clean = false;
        }
    }
    drop(metadata_trace);
    let paint_backed_inline = !DynamicTo::<LayoutInline>(object).is_null()
        && RequiresPaintBackedInlineFragment(
            &record.input.style,
            record.input.first_line_style.as_deref(),
        );

    if !layout_equivalent {
        unsafe { &mut *object }.SetNeedsLayoutAndIntrinsicWidthsRecalc(
            &raw const crate::internal::layout_invalidation_reason::kStyleChange,
        );
    }
    let set_style_trace =
        browser_tracing::span("layout", "layout_invalidation.NodeInput.SetStyle");
    if font_retained {
        // The resident pair differs from the canonical pair only by the
        // retained (identical) Font binding, so the admission diff is this
        // replacement's diff.
        unsafe { &mut *object }.SetStyleWithFieldDiff(layout_style, field_diff);
    } else {
        unsafe { &mut *object }.SetStyle(layout_style);
    }
    drop(set_style_trace);
    if kind != NodeKind::kText {
        let computed = unsafe { &*new_style };
        if computed.HasFilter()
            || computed.HasBackdropFilter()
            || (computed.HasTransform() && unsafe { &*object }.IsBox())
        {
            unsafe { &mut *object }.SetCanContainFixedPositionObjects(true);
            unsafe { &mut *object }.SetCanContainAbsolutePositionObjects(true);
        }
    }
    if !parent.is_null() {
        let layout_inline = DynamicTo::<LayoutInline>(object);
        if !layout_inline.is_null()
            && RuntimeEnabledFeatures::AnnotationSpaceOnStartEnabled()
            && unsafe { &*layout_inline }.IsInlineRubyText()
        {
            let view = unsafe { &*layout_inline }.View();
            unsafe { &mut *view }.SetContainsAnnotations();
        }
        if !layout_inline.is_null() && paint_backed_inline {
            unsafe { &mut *layout_inline }.SetIsInLayoutNGInlineFormattingContext(true);
            unsafe { &mut *layout_inline }.SetShouldCreateBoxFragmentDefault();
        }
    }
}

/// The element's own resident LayoutObjects (not generated content).
fn element_objects(storage: &mut LayoutObjectTreeStorage, id: u64) -> Vec<*mut LayoutObject> {
    storage
        .InputKeys(id)
        .to_vec()
        .into_iter()
        .filter_map(|key| storage.managed.get(&key))
        .filter(|record| {
            !record.input.style_generated
                && !unsafe { &*record.object }.WasDestroyedForTreeUpdate()
        })
        .map(|record| record.object)
        .collect()
}

/// HTMLMediaElement::UpdateLayoutObject: the canonical LayoutVideo of node
/// `id`, whose UpdateFromElement the caller runs. LayoutVideo reads the
/// element's state from the real node.
pub(super) fn update_video_layout_state(
    tree: &mut LayoutObjectTree,
    id: u64,
) -> Option<*mut LayoutObject> {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating);
    let mut result = None;
    for object in element_objects(storage, id) {
        if !unsafe { &*object }.IsVideo() {
            continue;
        }
        assert!(
            result.is_none(),
            "one canonical video LayoutObject per element"
        );
        result = Some(object);
    }
    result
}

/// LayoutObject::UpdateFromElement plus the attribute-change layout
/// invalidation (Element::AttributeChanged ->
/// LayoutObject::SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation
/// (layout_invalidation_reason::kAttributeChanged)) on node `id`'s own
/// objects: element state they read from the real node changed without a
/// ComputedStyle change.
#[inline(never)]
pub(super) fn update_from_element(tree: &mut LayoutObjectTree, id: u64) -> Vec<*mut LayoutObject> {
    let storage = unsafe { &mut *tree.storage_ };
    assert!(!storage.updating);
    let _factory_scope = LayoutObjectFactoryScope::new(&storage.factories);
    let objects = element_objects(storage, id);
    for &object in &objects {
        let current = unsafe { &mut *object };
        current.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
            &raw const crate::internal::layout_invalidation_reason::kAttributeChanged,
        );
        if current.IsLayoutImage() {
            // LayoutImage::UpdateFromElement / ImageChanged: its density and
            // error state come from the LayoutImageResource.
            let query = storage
                .factories
                .replaced_image_resource_facts
                .expect("LayoutImageResource facts query is not installed");
            let replaced = object.cast::<crate::internal::layout_replaced::LayoutReplaced>();
            let facts = query(unsafe { &*replaced });
            let ratio = if facts.metadata.is_some() && facts.device_pixel_ratio > 0.0 {
                facts.device_pixel_ratio as f64
            } else {
                1.0
            };
            let update = storage
                .factories
                .replaced_image_state_updater
                .expect("LayoutImage state updater is not installed");
            update(unsafe { &mut *replaced }, ratio, facts.error);
        }
        if current.IsVideo() {
            current.UpdateFromElement();
        }
        current.SetNeedsPaintPropertyUpdate();
    }
    objects
}
