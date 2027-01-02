//! Invalidation-owned retained LayoutObject admission and update transaction.

use super::*;
use foundation::Member;
use crate::internal::layout_block_flow::LayoutBlockFlow;

impl LayoutObjectTree {
    // Chromium core/dom/text.cc:466-529. Only update an ordinary, retained
    // text node here. Attachment still decides whitespace, first-letter,
    // generated content and changes to the structure of the subtree.
    pub(crate) fn UpdateTextLayoutObject(&mut self, id: u64, value: &str) -> bool {
        let storage = unsafe { &mut *self.storage_ };
        let [key] = storage.InputKeys(id) else { return false };
        let record = &storage.managed[key];
        if record.input.kind != NodeKind::kText
            || record.input.style_generated
            || !matches!(record.input.text.source, TextSource::Ordinary)
            || record.input.text.content == value
            || value.trim().is_empty()
        {
            return false;
        }
        let object = unsafe { &*record.object };
        if object.WasDestroyedForTreeUpdate() || !object.HasPreparedLayoutInput() {
            return false;
        }
        let Some(text) = (unsafe { DynamicTo::<LayoutText>(record.object).as_mut() }) else {
            return false;
        };
        if text.IsTextFragment() || text.IsSVGInlineText() || !text.HasValidInlineItems() {
            return false;
        }
        let key = key.clone();
        let old = BlinkString::FromUtf8(record.input.text.content.as_bytes());
        let replacement = BlinkString::FromUtf8(value.as_bytes());
        let diff = crate::internal::text_diff_range::TextDiffRange::Between(&old, &replacement);
        text.SetTextWithOffset(replacement, &diff);
        // A following attachment must see this value as already applied.
        let input = &mut storage.managed.get_mut(&key).unwrap().input;
        value.clone_into(&mut input.text.content);
        true
    }
}

/// The document resource client edges an attachment hands its LayoutObject
/// beside the ComputedStyle (SVGResources, LayoutImageResource; Blink keeps
/// them outside ComputedStyle).
pub(crate) enum StyleResources<'a> {
    /// The LayoutTreeBuilder's borrowed document bindings and ImageLoader's
    /// image. They become an owned projection only when the object takes them.
    Bindings(&'a StyleResourceBindings<'a>, Option<u64>),
    /// A projection an owner already holds (one restyle's shared resources).
    Owned(Arc<StyleResourceData>),
    /// A LayoutText without its own style takes its LayoutTreeBuilder
    /// parent's resource bindings with the parent's style.
    Inherited,
}

impl StyleResources<'_> {
    /// Whether `data` already holds exactly these resources.
    fn Matches(&self, data: &Arc<StyleResourceData>) -> bool {
        match self {
            Self::Bindings(bindings, image_resource_id) => {
                data.image_resource_id == *image_resource_id && bindings.MatchesData(data)
            }
            Self::Owned(owner) => Arc::ptr_eq(owner, data) || **owner == **data,
            Self::Inherited => unreachable!("inherited resources are resolved on the parent"),
        }
    }

    fn ToOwned(&self) -> Arc<StyleResourceData> {
        match self {
            Self::Bindings(bindings, image_resource_id) => {
                Arc::new(bindings.ToData(*image_resource_id))
            }
            Self::Owned(owner) => Arc::clone(owner),
            Self::Inherited => unreachable!("inherited resources are resolved on the parent"),
        }
    }
}

impl LayoutObjectTreeStorage {
    /// `style` is null only for a LayoutText that takes its parent's style
    /// (with `StyleResources::Inherited`).
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn Create(
        &mut self,
        parent: *mut LayoutObject,
        id: u64,
        kind: NodeKind,
        style: *const StyleComputedStyle,
        resources: StyleResources<'_>,
        debug_name: String,
        text: TextInput,
        style_generated: bool,
        existing_key: Option<InputKey>,
    ) -> *mut LayoutObject {
        create_managed_object(
            self,
            parent,
            id,
            kind,
            style,
            resources,
            debug_name,
            text,
            style_generated,
            existing_key,
        )
    }

    /// `Create` for a restyle whose resource projection the caller already
    /// owns. The retained input shares that owner instead of copying it, as
    /// Blink's LayoutObject::SetStyle retains the given ComputedStyle pointer
    /// (core/layout/layout_object.cc:2991-2995).
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn CreateWithStyleOwner(
        &mut self,
        parent: *mut LayoutObject,
        id: u64,
        kind: NodeKind,
        style: *const StyleComputedStyle,
        resources: Arc<StyleResourceData>,
        text: TextInput,
        existing_key: InputKey,
    ) -> *mut LayoutObject {
        create_managed_object(
            self,
            parent,
            id,
            kind,
            style,
            StyleResources::Owned(resources),
            String::new(),
            text,
            false,
            Some(existing_key),
        )
    }
}

fn update_managed_text(text: &mut LayoutText, input: &TextInput) {
    let data = BlinkString::FromUtf8(input.content.as_bytes());
    #[cfg(feature = "translation_in_progress")]
    if let Some(fragment) = unsafe {
        DynamicTo::<crate::layout_text_fragment::LayoutTextFragment>(text as *mut LayoutText).as_mut()
    } {
        // FirstLetterPseudoElement::DetachLayoutTree
        // (first_letter_pseudo_element.cc:408-421). Restore the whole
        // Text and remove both links. A subsequent data change reattaches.
        debug_assert!(matches!(input.source, TextSource::Ordinary));
        let length = data.length();
        fragment.SetTextFragment(data, 0, length);
        fragment.SetFirstLetterPseudoElement(None);
        fragment.SetIsRemainingTextLayoutObject(false);
        return;
    }
    text.ForceSetText(data);
}

// This is deliberately a free function: inherent method symbols omit the
// source module, while this frame keeps per-node update cost package-qualified.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn create_managed_object(
    storage: &mut LayoutObjectTreeStorage,
    parent: *mut LayoutObject,
    id: u64,
    kind: NodeKind,
    style: *const StyleComputedStyle,
    resources: StyleResources<'_>,
    debug_name: String,
    text: TextInput,
    style_generated: bool,
    existing_key: Option<InputKey>,
) -> *mut LayoutObject {
    // CompleteUpdate installs these scopes once for the complete
    // attachment transaction. Compatible SetStyle updates are local and
    // retain standalone scopes here.
    let _heap_scope = (!storage.updating).then(LayoutHeapScope::new);
    if existing_key.is_none() {
        storage.input_index.take();
    }
    if kind == NodeKind::kText {
        assert!(!parent.is_null(), "LayoutText cannot be the layout root");
    }
    // Text::RecalcTextStyle / LayoutText: a LayoutText without its own style
    // takes its LayoutTreeBuilder parent's style and resource bindings.
    let (style, resources) = if style.is_null() {
        assert!(
            kind == NodeKind::kText && matches!(resources, StyleResources::Inherited),
            "only a LayoutText takes its parent's style"
        );
        let parent_object = unsafe { &*parent };
        let parent_resources = parent_object.Attachment().map_or_else(
            || Arc::new(StyleResourceData::default()),
            |attachment| Arc::clone(&attachment.style_resources),
        );
        (
            parent_object.StyleRef() as *const StyleComputedStyle,
            StyleResources::Owned(parent_resources),
        )
    } else {
        (style, resources)
    };
    let targeted_style_update = existing_key.is_some();
    let place = existing_key.is_none();
    let key = existing_key.unwrap_or_else(|| {
        let base = (
            id,
            kind as i32,
            style_generated,
            Arc::<str>::from(debug_name),
        );
        let occurrence = storage.occurrences.entry(base.clone()).or_insert(0);
        let key = InputKey(base.0, base.1, base.2, base.3, *occurrence);
        *occurrence += 1;
        key
    });
    // Element::CreateLayoutObject's class choice beyond `kind`, read from the
    // real node under the TreeUpdate lease.
    let identity = if style_generated || kind == NodeKind::kText {
        ElementLayoutIdentity::default()
    } else {
        ElementLayoutIdentity::OfId(id)
    };
    let mut previous = storage.pending.remove(&key);
    let reattach = storage.reattach.contains(&id);
    // ImageLoader::UpdateLayoutObject keeps the previous completed resource
    // while a replacement is pending. Read the resident LayoutImageResource
    // before rebuilding the retained input so a pending DOM candidate cannot
    // erase the image id used by Paint.
    let resident_image_facts = previous.as_ref().and_then(|old| {
        let object = unsafe { &*old.object };
        if object.WasDestroyedForTreeUpdate() {
            return None;
        }
        (!style_generated && object.IsLayoutImage()).then(|| {
            let factory = storage.registry.objects.Replaced();
            factory.ImageResourceFacts(unsafe {
                &*old
                    .object
                    .cast::<crate::internal::layout_replaced::LayoutReplaced>()
            })
        })
    });
    // Compare borrowed inputs before making owned descriptors: unchanged nodes
    // need neither strings nor a resource projection.
    if let Some(old) = previous.as_ref() {
        if !reattach
            && !unsafe { &*old.object }.WasDestroyedForTreeUpdate()
            && old.parent == parent
            && old.input.id == id
            && old.input.kind == kind
            && old.input.style_generated == style_generated
            && old.input.computed_style == style
            && resources.Matches(&old.input.resources)
            && old.input.text == text
            && old.input.identity == identity
        {
            let object = old.object;
            if place {
                storage.Place(parent, object);
            }
            storage.stats.reused += 1;
            if storage.partial_index.is_some() {
                storage.attached_keys.push(key.clone());
            }
            storage.managed.insert(key, previous.take().unwrap());
            return object;
        }
    }
    let fonts: *mut dyn FontResolver = &mut *storage.fonts;
    // SAFETY: `fonts` is boxed in this Storage and outlives the scope;
    // the scope only installs its pointer in the thread-local slot.
    let _font_scope =
        (!storage.updating).then(|| unsafe { FontResolverScope::new_from_raw(fonts) });
    let _factory_scope =
        (!storage.updating).then(|| LayoutObjectFactoryScope::new(&storage.registry.objects));
    // The document resource projection, with ImageLoader's resident image
    // identity.
    let resident_image_resource_id = resident_image_facts
        .as_ref()
        .and_then(|facts| facts.metadata.map(|metadata| metadata.id));
    let mut input_resources = resources.ToOwned();
    if resident_image_facts.is_some()
        && input_resources.image_resource_id != resident_image_resource_id
    {
        Arc::make_mut(&mut input_resources).image_resource_id = resident_image_resource_id;
    }
    // cpp: core/layout/layout_object.cc:2991-2995, layout_object.h:3518-3522.
    // LayoutObject::SetStyle retains the style pointer it is given.
    let input = AttachmentInput {
        id,
        kind,
        style_generated,
        computed_style: style,
        resources: input_resources,
        text,
        identity,
    };
    storage.counters_changed |= previous.as_ref().map_or_else(
        || input.AffectsCounters(),
        |old| old.input.CounterScopeChanged(unsafe { &*style }),
    );
    let mut reattached_font = None;
    if let Some(old) = &previous {
        let compatible = if targeted_style_update {
            LayoutObjectTreeStorage::StyleUpdateCompatible(old, parent, &input, style)
        } else {
            LayoutObjectTreeStorage::Compatible(old, parent, &input, style)
        };
        if reattach || unsafe { &*old.object }.WasDestroyedForTreeUpdate() || !compatible {
            // Blink's Font belongs to ComputedStyle, not to the class of
            // LayoutObject selected by display (font_builder.cc:656-675).
            // An ancestor may already have destroyed this box. Only read
            // the retained attachment, whose bound_font is traced until
            // finish_update retires the old allocation, never its StyleRef.
            if kind != NodeKind::kText && !style_generated && old.input.identity == identity {
                reattached_font = unsafe { &*old.object }.Attachment().and_then(|attachment| {
                    let font = attachment.bound_font.Get();
                    (attachment.font_binding_clean
                        && !font.is_null()
                        && attachment.first_line_style.Get().is_null()
                        && FontRequestInputsEqual(
                            unsafe { old.input.computed_style.as_ref() }?,
                            unsafe { &*style },
                        ))
                    .then_some(font)
                });
            }
            if !unsafe { &*old.object }.WasDestroyedForTreeUpdate() {
                unsafe { &mut *old.object }.Destroy();
            }
            // Node::DetachLayoutTree: the retired object leaves its
            // attachment position immediately; the replacement is placed
            // in its stead below.
            layout_invalidation_package::unlink_attachment(storage, old.object);
            if old.object == storage.root.Get() {
                storage.root = Persistent::from_ptr(std::ptr::null_mut());
            }
            storage.stats.removed += 1;
            // Keep the old allocation rooted until the transaction's
            // destruction phase has completed, including unwind cleanup.
            storage.retired.push(old.object);
            previous = None;
        }
    }
    let same_non_style_inputs = previous
        .as_ref()
        .is_some_and(|old| NonStyleInputsEqual(&input, &old.input));
    // cpp: core/layout/layout_object.cc:2991-3030 (LayoutObject::SetStyle)
    // computes VisualInvalidationDiff once per style replacement.
    // LayoutObject::ApplyFirstLineChanges (layout_object.cc:3511-3556).
    // Font binding can clone the canonical style without its pseudo cache.
    // Diff the two input owners, not the platform-bound objects.
    let line_diff = previous
        .as_ref()
        .filter(|old| unsafe { &*old.object }.IsLayoutBlockFlow())
        .and_then(|old| unsafe { old.input.computed_style.as_ref() })
        .map(|old| old.FirstLineStyleDifference(unsafe { &*style }))
        .unwrap_or_default();
    let paint_only = previous.as_ref().is_some_and(|old| {
        same_non_style_inputs
            && !line_diff.NeedsFullLayout()
            && AttachedStyleLayoutEquivalent(
                unsafe { &*old.object },
                old.input.computed_style,
                style,
                None,
            )
    });
    // A paint-only style change retains geometry, not the old style object.
    // Blink's LayoutObject::SetStyle installs the new ComputedStyle even
    // when StyleDifference does not require layout; Paint then observes
    // updated StyleImage/effect/color data through StyleRef(). A LayoutText
    // takes its explicit style or its parent's (Text::RecalcTextStyle ->
    // LayoutText::SetStyle).
    //
    // A geometry-only style change (width, inset, ...) keeps the element's
    // font request: retain its resolved platform Font as Chromium's
    // FontBuilder retains the Font of an unchanged font description, instead
    // of re-resolving it and dirtying layout for kFontsChanged.
    let font_request_retained = !paint_only
        && kind != NodeKind::kText
        && previous.as_ref().is_some_and(|old| {
            let old_style = unsafe { &*old.object }.StyleRef();
            !old_style.BoundFont().is_null()
                && unsafe { old.input.computed_style.as_ref() }.is_some_and(|old_canonical| {
                    FontRequestInputsEqual(old_canonical, unsafe { &*style })
                })
        });
    let layout_style = if let Some(font) = reattached_font {
        // Install just the Font on the new canonical style. In particular,
        // the container font and all geometry come from the new attachment.
        let mut builder = layout_style::style::computed_style::ComputedStyleBuilder::from_style(
            unsafe { &*style },
        );
        builder.SetFont(Member::from_ptr(font));
        builder.TakeStyle()
    } else if paint_only || font_request_retained {
        let old = previous
            .as_ref()
            .expect("paint-only update has a previous object");
        PreservePaintOnlyFontBinding(style, unsafe { &*old.object }.StyleRef())
    } else {
        style
    };
    let old_font_binding_clean = previous.as_ref().is_some_and(|old| {
        unsafe { &*old.object }
            .Attachment()
            .is_some_and(|attachment| attachment.font_binding_clean)
    });
    // Text::data() of a newly attached text node: LayoutText takes the same
    // string the node holds (Text::CreateTextLayoutObject).
    let object = if let Some(old) = &previous {
        storage.stats.updated += 1;
        if kind == NodeKind::kText && old.input.text != input.text {
            update_managed_text(unsafe { &mut *DynamicTo::<LayoutText>(old.object) }, &input.text);
        }
        // `paint_only` is exactly same_non_style_inputs && the
        // LayoutEquivalent result for this same `old`; reuse it rather than
        // diffing the same two ComputedStyles again.
        if !paint_only {
            unsafe { &mut *old.object }.SetNeedsLayoutAndIntrinsicWidthsRecalc(
                &raw const crate::internal::layout_invalidation_reason::kStyleChange,
            );
        }
        old.object
    } else {
        let layout_text = if kind == NodeKind::kText {
            let text = BlinkString::FromUtf8(input.text.content.as_bytes());
            if text.IsNull() {
                panic!("LayoutText must contain valid UTF-8");
            }
            text
        } else {
            BlinkString::default()
        };
        // LayoutTreeBuilder::CreateLayoutObject over the real DOM node the
        // attachment names (`id`), read under the TreeUpdate Document lease;
        // ids the DOM does not own (generated children) have no node.
        let dom_node = crate::layout_engine::document_lease::LeasedDocument().and_then(
            |document| {
                document
                    .FindNodeById(id)
                    .map(|index| document.LiveNodeAt(index).Handle())
            },
        );
        let (first_letter, counter) = match &input.text.source {
            TextSource::Ordinary => (None, None),
            TextSource::FirstLetter(part) => (Some(*part), None),
            TextSource::Counter(data) => {
                // core/dom/pseudo_element.cc:665-677. Resolve after the
                // complete attachment, including partial reconciliations.
                storage.counters_changed = true;
                let view = DynamicTo::<crate::internal::layout_view::LayoutView>(storage.root.Get());
                let creation = super::super::layout_object_factory_set::CounterCreation {
                    content: unsafe { data.Get().as_ref() }.expect("counter content"),
                    view: unsafe { view.as_ref() }.expect("attached document view"),
                };
                (None, Some(creation))
            }
        };
        let created = CreateLayoutObject(
            &crate::internal::layout_object_factory_set::LayoutObjectCreation {
                node: dom_node,
                kind,
                style_generated,
                text: &layout_text,
                first_letter,
                counter,
                parent,
            },
            unsafe { &*layout_style },
            &storage.registry.objects,
        );
        // Blink core/dom/layout_tree_builder.cc:105-149. A generated box
        // or an SVG element can be invalid under its actual layout parent.
        // Reject it before binding the node, setting style or recording links.
        // Text and replaced objects use separate attachment paths.
        if !matches!(kind, NodeKind::kText | NodeKind::kReplaced | NodeKind::kFrame)
            && unsafe { parent.as_ref() }.is_some_and(|parent| {
                parent.IsSVG() && !parent.IsChildAllowed(created, unsafe { &*layout_style })
            })
        {
            unsafe { &mut *created }.Destroy();
            return std::ptr::null_mut();
        }
        storage.stats.created += 1;
        // Every builder-created object stands for a source node (generated
        // content for its PseudoElement), so it is not anonymous.
        unsafe { &mut *created }.SetIsAttachedForTreeUpdate();
        // The factory's classification, fixed on the object at creation.
        unsafe { &mut *created }.SetSourceKind(kind);
        unsafe { &mut *created }.SetIsStyleGenerated(style_generated);
        created
    };
    // LayoutObject::FirstLineStyleWithoutFallback (layout_object.cc:4458-4484).
    // Use the incoming display for BehavesLikeBlockContainer: SetStyle has
    // not installed it yet. LayoutText delegates to its parent at lookup.
    let first_line = if unsafe { &*object }.IsLayoutBlockFlow() {
        unsafe { &*style }.CachedFirstLineStyleForLayout()
    } else {
        None
    };
    storage.may_have_first_line_styles |= first_line.is_some();
    // Preserve the platform Font only when the canonical first-line
    // request is unchanged, just like the ordinary style above. Changing
    // the first-line color alone need not rebind fonts and relayout.
    let previous_line = first_line.and_then(|line| {
        let old = previous.as_ref().filter(|_| old_font_binding_clean)?;
        let old_line = unsafe { old.input.computed_style.as_ref() }?.CachedFirstLineStyleForLayout()?;
        if !FontRequestInputsEqual(old_line, line) {
            return None;
        }
        unsafe { (&*old.object).AttachedFirstLineStyle().as_ref() }
    });
    let bound_line = match (first_line, previous_line) {
        (Some(line), Some(old)) => PreservePaintOnlyFontBinding(line, old),
        (Some(line), None) => std::ptr::from_ref(line),
        (None, _) => std::ptr::null(),
    };
    {
        // The attachment inputs beside the ComputedStyle. Installed before
        // SetStyle: StyleDidChange may read the resource bindings
        // (PaintLayer, SVG resources).
        let attachment = unsafe { &mut *object }.AttachmentMut();
        attachment.source_id = id;
        attachment.debug_name = Some(Arc::clone(&key.3));
        attachment.style_resources = Arc::clone(&input.resources);
        attachment.first_line_style = Member::from_ptr(bound_line.cast_mut());
        attachment.first_line_style_resources = None;
        // A retained font request keeps its resolved Font; any other style
        // replacement is rebound by the next PrepareTree.
        // PrepareTree still rebinds every object on a new font environment.
        if let Some(font) = reattached_font {
            attachment.bound_font = Member::from_ptr(font);
        }
        attachment.font_binding_clean = (first_line.is_none() || previous_line.is_some())
            && (reattached_font.is_some()
                || ((paint_only || font_request_retained) && old_font_binding_clean));
        // Element::DetachLayoutTree's identity notification belongs to an
        // element's own LayoutObject.
        attachment.detach_sink = (kind != NodeKind::kText && !style_generated)
            .then(|| storage.detached_elements.clone());
    }
    // The same LayoutTreeBuilder step over the real DOM node: point
    // Node::layout_object_ at the object constructed over it, under the
    // TreeUpdate Document lease, before StyleDidChange may create PaintLayer
    // and its scrollable area.
    unsafe { &mut *object }.BindDOMNode();
    let set_style_trace = targeted_style_update
        .then(|| browser_tracing::span("layout", "layout_invalidation.NodeInput.SetStyle"));
    unsafe { &mut *object }.SetStyle(layout_style);
    drop(set_style_trace);
    if line_diff.NeedsFullLayout() {
        unsafe { &mut *object }.SetNeedsCollectInlines();
    }
    // LayoutObject::ApplyFirstLineChanges (layout_object.cc:3545-3556).
    // The block and its text have separate display item clients.
    if line_diff.NeedsNormalPaintInvalidation() {
        let block = unsafe { &mut *DynamicTo::<LayoutBlockFlow>(object) };
        if let Some(container) = unsafe { block.NearestInnerBlockWithFirstLine().as_mut() } {
            container.SetShouldDoFullPaintInvalidationForFirstLine();
        }
    }
    if unsafe { &*object }.IsLayoutImage() {
        // LayoutImage::UpdateAfterLayout's ImageDevicePixelRatio and error
        // state come from its LayoutImageResource.
        let factory = storage.registry.objects.Replaced();
        let facts = factory.UpdateImageState(unsafe {
            &mut *object.cast::<crate::internal::layout_replaced::LayoutReplaced>()
        });
        if previous.is_none() && (facts.metadata.is_some() || facts.error) {
            unsafe { &*object.cast::<crate::internal::layout_replaced::LayoutInputReplaced>() }
                .IncrementVisuallyNonEmptyPixelCountIfNeeded();
        }
    }
    if unsafe { &*object }.IsVideo() {
        // Source: core/layout/layout_video.cc:165-173. UpdateFromElement
        // refreshes LayoutVideo's natural dimensions before the next layout;
        // the package callback preserves that derived-object ownership.
        storage.registry.objects.Replaced().UpdateVideoState(unsafe {
            &mut *object.cast::<crate::internal::layout_replaced::LayoutReplaced>()
        });
    }

    let computed = unsafe { &*style };
    if kind != NodeKind::kText
        && (computed.HasFilter()
            || computed.HasBackdropFilter()
            || (computed.HasTransform() && unsafe { &*object }.IsBox()))
    {
        unsafe { &mut *object }.SetCanContainFixedPositionObjects(true);
        unsafe { &mut *object }.SetCanContainAbsolutePositionObjects(true);
    }
    if previous.is_none() {
        storage.objects.insert(object, Persistent::from_ptr(object));
    }
    let record = ManagedObject {
        object,
        parent,
        input_style_roots: RetainInputStyles(&input, style),
        input,
        effective_computed_style: style,
    };
    let record = if let Some(mut previous) = previous {
        *previous = record;
        previous
    } else {
        Box::new_in(record, storage.owner.clone())
    };
    if storage.partial_index.is_some() {
        storage.attached_keys.push(key.clone());
    }
    storage.managed.insert(key, record);
    if place {
        storage.Place(parent, object);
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
        // ShouldCreateBoxFragment is decided by LayoutInline::StyleDidChange
        // and InlineNode::CollectInlinesInternal (both call
        // UpdateShouldCreateBoxFragment, layout_inline.cc:233-250).
    }
    object
}
