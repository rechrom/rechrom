#![allow(non_snake_case)]

use crate::{Document, UserInteractionState, DOM};
use layout::values::LayoutEditingState;
use layout::values::{CompatibilityMode as LayoutCompatibilityMode, Offset};
use layout::lifecycle::{PrePaintInputUpdate, Until};
use layout::mutation::LayoutMutation;
use std::rc::Rc;

// DOM owns style/input state. Chromium tree ownership and application of these
// synchronous mutation events belong to the Page's LayoutEngine.
//
// Kept: Document's LayoutTreeBuilder methods (core/dom/document.cc
// UpdateStyleAndLayoutTree, DetachLayoutTree; Element::AttachLayoutTree).
// Blink declares them on Document itself; here the Document arena lives in
// `dom_node`, below Layout, so the methods that hand LayoutMutations to the
// LayoutEngine are this extension trait on it, in the crate above Layout.
// Callers bring it into scope with `use dom::DOMLayoutMutations`.
//
// Each receiver gets the Document borrowed shared with the mutation, so the
// caller passes it straight to `LayoutEngine::Apply(document, mutation)`:
// Blink's Layout runs inside Document's lifecycle and reads the live nodes
// (LayoutObject::GetNode) without mutating the DOM tree. The emitters hold
// no `&mut` borrow of the Document while a receiver runs.
pub trait DOMLayoutMutations {
    fn DetachLayoutTree(&self, receive: impl FnMut(&Document, LayoutMutation<'_>));
    fn EmitLayoutMutations(
        &mut self,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    );
    fn EmitPaintStyle(&self, node_id: u64, receive: impl FnMut(&Document, LayoutMutation<'_>)) -> bool;
    fn EmitGeometryInput(
        &self,
        node_id: u64,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool;
    fn EmitPaintInputs(
        &self,
        node_id: u64,
        interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool;
    fn EmitScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool;
    fn EmitEditing(&self, node_id: u64, receive: impl FnMut(&Document, LayoutMutation<'_>)) -> bool;
    fn EmitEditingState(
        &self,
        state: Rc<LayoutEditingState>,
        receive: impl FnMut(&Document, LayoutMutation<'_>),
    );
    /// Document::UpdateStyleAndLayoutTree's layout-tree stage on the frame's
    /// LayoutEngine (document.cc:2625-2672 -> StyleEngine::RebuildLayoutTree,
    /// Element::RebuildLayoutTree / AttachLayoutTree through
    /// LayoutTreeBuilder): the document mode Layout reads, then the
    /// element-local style inputs and attachment, then the detach effects.
    fn UpdateLayoutTree(&mut self, engine: &mut dyn layout::lifecycle::ILayoutEngine, interaction: &UserInteractionState);
    /// Document::Shutdown -> Document::DetachLayoutTree on the frame's
    /// LayoutEngine, with the detach effects recorded on the Document.
    fn DetachLayoutTreeFromEngine(&self, engine: &mut dyn layout::lifecycle::ILayoutEngine);
    /// The paint-only style lifecycle (LocalFrameView::UpdateLifecyclePhases
    /// without layout): Element::RecalcOwnStyle's paint-only
    /// LayoutObject::SetStyle (diff.NeedsPaintInvalidationOnly ->
    /// SetNeedsPaintPropertyUpdate) for the pending paint-style elements on
    /// the resident result, or, when an input cannot be applied in place,
    /// the layout-tree stage and the document-wide paint-input export.
    /// Returns whether the resident result is current for PrePaint; false
    /// means the caller must run layout.
    fn UpdatePaintInputs(&mut self, engine: &mut dyn layout::lifecycle::ILayoutEngine, interaction: &UserInteractionState) -> bool;
    /// Compositor-friendly animated paint styles (`LayoutMutation::
    /// PaintStyle`) for `nodes`, sampled this animation batch, on the
    /// resident result. Any missing or geometry-dirty object rejects the
    /// whole update. Returns whether the resident result is current for
    /// PrePaint.
    fn UpdateAnimatedPaintInputs(&self, engine: &mut dyn layout::lifecycle::ILayoutEngine, nodes: &[u64]) -> bool;
}

impl DOMLayoutMutations for DOM {
    /// Document::Shutdown -> Document::DetachLayoutTree
    /// (core/dom/document.cc:3315-3428, DetachLayoutTree at 3428): Layout
    /// destroys the LayoutView and the whole resident tree now, before
    /// StyleEngine::DidDetach.
    fn DetachLayoutTree(&self, mut receive: impl FnMut(&Document, LayoutMutation<'_>)) {
        receive(self.GetDocument(), LayoutMutation::TreeUpdate(&mut |update| {
            update.DetachDocumentLayoutTree()
        }));
    }

    /// Document::UpdateStyleAndLayoutTree's layout-tree stage
    /// (core/dom/document.cc:2625-2672): element-local style inputs, then
    /// Element::RebuildLayoutTree per dirty root, else the whole-document
    /// AttachLayoutTree.
    fn EmitLayoutMutations(
        &mut self,
        interaction: &UserInteractionState,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) {
        // ContainerNode::RemoveBetween -> Node::DetachLayoutTree
        // (container_node.cc:1039-1065, element.cc:4894-4959): a removed
        // subtree's LayoutObjects are destroyed at removal, child before
        // parent, before any later attachment. The removal recorded the old
        // flat-tree identities; destroy them before this lifecycle's
        // Element::RebuildLayoutTree, so a node moved under a new parent is
        // never attached while its old LayoutObjects (and their retained
        // attachment inputs) are still resident under the old parent.
        let detachments = self.GetDocumentMut().TakeLayoutTreeDetachments();
        if !detachments.is_empty() {
            let mut trace = browser_tracing::span("layout", "DOM.DetachRemovedLayoutTrees");
            trace.set("roots", detachments.len() as f64);
            let document = self.GetDocument();
            receive(document, LayoutMutation::TreeUpdate(&mut |update| {
                for detachment in &detachments {
                    for &node in &detachment.nodes {
                        update.DetachLayoutTree(node, false);
                        document.DidDetachRemovedNode(node);
                    }
                }
            }));
            self.GetDocumentMut().DidDetachLayoutTrees();
        }
        // CharacterData::DidModifyData -> Text::UpdateTextLayoutObject.
        // Hand retained text to Layout before attachment invalidates its
        // previous inline items. The dirty parent still goes through the
        // ordinary whitespace and reattachment decisions below.
        let document = self.GetDocument();
        let state = document.StyleState();
        if !state.layout_inputs_require_tree && !state.layout_tree_roots.is_empty() {
            let mut edits = state.editing_input_nodes.iter().filter_map(|&id| {
                let index = document.FindNodeById(id)?;
                let node = document.Node(index);
                if node.Type() != crate::persistent_document::DOMNodeType::kText
                    || !state.layout_tree_roots.contains(&document.Node(node.Parent()?).Id())
                    || !document.IsConnectedToDocument(index)
                {
                    return None;
                }
                Some(node)
            }).peekable();
            if edits.peek().is_some() {
                receive(document, LayoutMutation::TreeUpdate(&mut |update| {
                    for node in edits.by_ref() {
                        update.UpdateTextLayoutObject(node.Id(), node.Data());
                    }
                }));
            }
        }
        // LayoutObjects read editing facts (Node::IsEditable,
        // CanStartSelection) on their live node; nothing is copied to Layout.
        self.GetDocumentMut()
            .StyleStateMut()
            .editing_input_nodes
            .clear();
        let state = self.GetDocument().StyleState();
        let mut trace = browser_tracing::span("layout", "DOM.EmitLayoutMutations");
        trace.set(
            "requires_tree",
            state.layout_inputs_require_tree as u8 as f64,
        );
        trace.set("attachment_roots", state.layout_tree_roots.len() as f64);
        trace.set("reattach_nodes", state.layout_reattach_nodes.len() as f64);
        trace.set("reattach", state.impact.reattach as u8 as f64);
        trace.set(
            "paint_requires_export",
            state.paint_style_requires_export as u8 as f64,
        );
        trace.set("layout_style_nodes", state.layout_style_nodes.len() as f64);
        trace.set("paint_style_nodes", state.paint_style_nodes.len() as f64);
        // Style/layout can already have consumed attachment inputs during a
        // synchronous query while the frame's paint impact remains pending.
        // Blink's LayoutView exists from Document::Initialize on
        // (document.cc:3292-3306), so with no layout-tree work pending
        // Document::UpdateStyleAndLayoutTree attaches nothing. Layout knows
        // whether its LayoutView is resident; a new engine still attaches the
        // whole document in the same transaction.
        if !state.layout_inputs_require_tree
            && state.layout_tree_roots.is_empty()
            && state.layout_reattach_nodes.is_empty()
            && state.layout_style_nodes.is_empty()
            && state.geometry_input_nodes.is_empty()
        {
            let owner: &DOM = self;
            receive(owner.GetDocument(), LayoutMutation::TreeUpdate(&mut |update| {
                if !update.HasLayoutView() {
                    super::AttachLayoutTree(owner, interaction, update);
                }
            }));
            self.GetDocumentMut().ApplyPendingScrollMarkerGroupPopulations();
            EmitPendingSVGResourceInvalidations(self, &mut receive);
            return;
        }
        // Paint impact remains pending until frame commit. Only unconsumed
        // attachment/style inputs decide whether this layout needs a rebuild.
        // Element::RecalcOwnStyle applies ordinary SetStyle updates even when
        // another element in the same lifecycle needs layout-tree attachment.
        // Keep those two work lists independent: one structural root must not
        // turn every unrelated style input into a subtree transaction.
        let can_apply_local = !state.layout_inputs_require_tree;
        let reattach_nodes = state.layout_reattach_nodes.clone();
        let can_consume_unrepresented_geometry =
            can_apply_local && state.layout_tree_roots.is_empty() && reattach_nodes.is_empty();
        // Style publishes this work in its parent-first recalc order. Preserve
        // that source order instead of recovering it from the DOM afterward.
        let mut nodes = state.layout_style_nodes.iter().copied().collect::<Vec<_>>();
        let mut needs_parent_sort = false;
        for &id in &state.geometry_input_nodes {
            if !state.layout_style_nodes.contains(&id) {
                nodes.push(id);
                needs_parent_sort = true;
            }
        }
        trace.set("requires_parent_sort", needs_parent_sort as u8 as f64);
        let document = self.GetDocument();
        if needs_parent_sort {
            // Geometry-only updates can enter outside Style traversal. Mixed
            // work retains the conservative parent-first fallback.
            nodes.sort_by_cached_key(|&id| {
                let mut depth = 0;
                let mut node = document.FindNodeById(id);
                while let Some(index) = node {
                    depth += 1;
                    node = document.FlatTreeParentElement(index);
                }
                (depth, id)
            });
        }
        let mut locally_applied = Vec::new();
        let mut local_attempts = 0;
        let mut unrepresented_geometry = 0;
        if can_apply_local {
            for id in nodes {
                if reattach_nodes.contains(&id) {
                    continue;
                }
                local_attempts += 1;
                // A geometry-only notification for an element suppressed by
                // display:none has no resident LayoutObject to update. Blink
                // consumes that notification without reattaching an ancestor;
                // a later style/display transition schedules its own tree
                // work. Generated pseudos remain structural because they may
                // still own exported layout objects.
                let geometry_has_no_layout_consumer = can_consume_unrepresented_geometry
                    && state.geometry_input_nodes.contains(&id)
                    && !state.layout_style_nodes.contains(&id)
                    && document
                        .FindNodeById(id)
                        .and_then(|index| document.ResolvedStyleFor(index))
                        .is_some_and(|resolved| {
                            !resolved.generates_box
                                && resolved.before.is_none()
                                && resolved.after.is_none()
                                && resolved.first_letter.is_none()
                                && resolved.placeholder.is_none()
                                && resolved.marker.is_none()
                                && resolved.scroll_marker.is_none()
                                && resolved.scroll_marker_group_before.is_none()
                                && resolved.scroll_marker_group_after.is_none()
                        });
                let geometry_only = state.geometry_input_nodes.contains(&id)
                    && !state.layout_style_nodes.contains(&id);
                let applied = geometry_has_no_layout_consumer
                    || if geometry_only {
                        self.EmitGeometryInput(id, interaction, &mut receive)
                    } else {
                        let applied = EmitSetStyleWithTextChildren(self, id, false, &mut receive);
                        // A geometry input is its own layout invalidation, not
                        // implied by the element's restyle: a style that
                        // computes equal leaves the LayoutObject clean, but
                        // e.g. DisplayLockContext::MarkForLayoutIfNeeded
                        // (display_lock_context.cc:666-705) still marks the
                        // locked element for layout when a forced update scope
                        // starts.
                        if applied && state.geometry_input_nodes.contains(&id) {
                            self.EmitGeometryInput(id, interaction, &mut receive);
                        }
                        applied
                    };
                if applied {
                    unrepresented_geometry += geometry_has_no_layout_consumer as usize;
                    locally_applied.push(id);
                }
            }
        }
        if !locally_applied.is_empty() {
            let state = self.GetDocumentMut().StyleStateMut();
            for id in &locally_applied {
                state.layout_style_nodes.remove(id);
                state.geometry_input_nodes.remove(id);
            }
        }
        trace.set("local_inputs_attempted", local_attempts as f64);
        trace.set("local_inputs_applied", locally_applied.len() as f64);
        trace.set(
            "geometry_inputs_without_layout_object",
            unrepresented_geometry as f64,
        );
        let state = self.GetDocument().StyleState();
        let has_pending_attachment = state.layout_inputs_require_tree
            || !state.layout_tree_roots.is_empty()
            || !state.layout_reattach_nodes.is_empty()
            || !state.layout_style_nodes.is_empty()
            || !state.geometry_input_nodes.is_empty();
        let mut accepted = !locally_applied.is_empty() && !has_pending_attachment;
        if !accepted && !state.layout_inputs_require_tree {
            accepted =
                super::persistent_tree_builder::RebuildLayoutTree(self, interaction, &mut receive);
        }
        if !accepted {
            // The whole-document attach always applies.
            let owner: &DOM = self;
            receive(owner.GetDocument(), LayoutMutation::TreeUpdate(&mut |update| {
                super::AttachLayoutTree(owner, interaction, update)
            }));
            accepted = true;
        }
        if accepted {
            let state = self.GetDocumentMut().StyleStateMut();
            state.layout_inputs_require_tree = false;
            state.layout_tree_roots.clear();
            state.child_needs_reattach_layout_tree.clear();
            state.layout_reattach_nodes.clear();
            state.layout_style_nodes.clear();
            state.geometry_input_nodes.clear();
        }
        // ScrollMarkerPseudoElement::AttachLayoutTree's SetScrollMarkerGroup
        // for the groups this attach populated (PopulateScrollMarkerGroup).
        self.GetDocumentMut().ApplyPendingScrollMarkerGroupPopulations();
        EmitPendingSVGResourceInvalidations(self, &mut receive);
    }

    /// Emit the resolved style for one element whose animation sample contains
    /// only non-geometric paint properties. LayoutEngine still validates the
    /// resident source object before accepting the targeted update.
    fn EmitPaintStyle(
        &self,
        node_id: u64,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>),
    ) -> bool {
        let document = self.GetDocument();
        let Some(index) = document.FindNodeById(node_id) else {
            return false;
        };
        let Some(resolved) = document.ResolvedStyleFor(index) else {
            return false;
        };
        let style = resolved.computed_style_owner.Get();
        let Some(style) = (unsafe { style.as_ref() }) else {
            return false;
        };
        let replaced_image_shader = None;
        let style_resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
        receive(document, LayoutMutation::PaintStyle {
            node_id,
            style,
            resources: &style_resources,
        });
        true
    }

    /// Element state a LayoutObject reads from its node changed without a
    /// ComputedStyle change (an attribute, a resource completion, a scroll
    /// offset, a display lock): Element::AttributeChanged and the resource
    /// observers notify the element's existing LayoutObject
    /// (LayoutObject::UpdateFromElement). A whitespace text child may
    /// legitimately have no LayoutObject and cannot reject that update.
    fn EmitGeometryInput(
        &self,
        node_id: u64,
        _interaction: &UserInteractionState,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool {
        let document = self.GetDocument();
        if document.FindNodeById(node_id).is_none() {
            return false;
        }
        receive(document, LayoutMutation::UpdateFromElement { node_id })
    }

    /// Element::RecalcOwnStyle in the paint-only lifecycle: the element's
    /// ComputedStyle, and its text children's inherited style, delivered to
    /// the resident objects through LayoutObject::SetStyle against the
    /// resident layout result.
    fn EmitPaintInputs(
        &self,
        node_id: u64,
        _interaction: &UserInteractionState,
        receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool {
        EmitSetStyleWithTextChildren(self, node_id, true, receive)
    }

    /// Return whether a live DOM node was found and its resident
    /// ScrollableArea took the scroll mutation. The offset lives only on
    /// that PaintLayerScrollableArea (paint_layer_scrollable_area.h
    /// `scroll_offset_`); the Document keeps no copy to replay later.
    fn EmitScrollOffset(
        &mut self,
        node_id: u64,
        offset: Offset,
        scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
    ) -> bool {
        if self.GetDocument().FindNodeById(node_id).is_none() {
            return false;
        }
        receive(self.GetDocument(), LayoutMutation::ScrollOffset {
            node_id,
            offset,
            scroll_type,
        })
    }

    fn EmitEditing(&self, node_id: u64, mut receive: impl FnMut(&Document, LayoutMutation<'_>)) -> bool {
        if self.GetDocument().FindNodeById(node_id).is_none() {
            return false;
        }
        receive(self.GetDocument(), LayoutMutation::Editing { node_id });
        true
    }

    fn EmitEditingState(
        &self,
        state: Rc<LayoutEditingState>,
        mut receive: impl FnMut(&Document, LayoutMutation<'_>),
    ) {
        receive(self.GetDocument(), LayoutMutation::EditingState(state));
    }

    fn UpdateLayoutTree(&mut self, engine: &mut dyn layout::lifecycle::ILayoutEngine, interaction: &UserInteractionState) {
        let _trace = browser_tracing::span("layout", "Document.UpdateLayoutTree");
        // Attachment is part of the synchronous style/layout lifecycle,
        // including forced layout from script. Its per-node LayoutHeapScopes
        // must not run a stop-the-world collection at each exit: allocation
        // pressure requests collection and the owner services it from a
        // low-priority turn (cppgc's scheduled-GC boundary).
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        // Document::SetCompatibilityMode is parser-owned document state that
        // LayoutView reads; Layout rejects an unchanged mode.
        engine.Apply(
            self.GetDocument(),
            LayoutMutation::CompatibilityModeChanged(LayoutCompatibilityModeOf(self.GetDocument())),
        );
        // A style change may dirty the LayoutView while the document is
        // already at StyleClean. That path never rewinds ScheduleLayout.
        let mut trace_style = browser_tracing::enabled();
        self.EmitLayoutMutations(interaction, |document, mutation| {
            let set_style = trace_style && matches!(mutation, LayoutMutation::SetStyle { .. });
            let invalidation = engine.Apply(document, mutation);
            if set_style && invalidation.layout {
                trace_style = false;
                dom_node::document_lifecycle::DocumentLifecycle::TraceInvalidateLayout(
                    document.Node(document.Root()).Id(),
                );
            }
            !invalidation.is_empty()
        });
        RecordLayoutDetachEffects(engine, self);
    }

    fn DetachLayoutTreeFromEngine(&self, engine: &mut dyn layout::lifecycle::ILayoutEngine) {
        self.DetachLayoutTree(|document, mutation| {
            engine.Apply(document, mutation);
        });
        RecordLayoutDetachEffects(engine, self);
    }

    fn UpdatePaintInputs(&mut self, engine: &mut dyn layout::lifecycle::ILayoutEngine, interaction: &UserInteractionState) -> bool {
        let mut trace = browser_tracing::span("layout", "Document.UpdatePaintInputs");
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let state = self.GetDocument().StyleState();
        let mut nodes = Vec::new();
        let mut area_images = Vec::new();
        // ImagePainter reads the focused HTMLAreaElement through its
        // LayoutImage. A style/focus change on the display:none area
        // therefore notifies the associated image's LayoutImage
        // (LayoutImage::AreaElementFocusChanged), not an invented area box.
        for id in state.paint_style_nodes.iter().copied() {
            if let Some(image) = self.GetDocument().ImageMapImageForAreaId(id) {
                if self.GetDocument().ImageMapAreaHasPotentialPath(id) && !area_images.contains(&image) {
                    area_images.push(image);
                }
                continue;
            }
            if !nodes.contains(&id) {
                nodes.push(id);
            }
        }
        trace.set("requires_export", state.paint_style_requires_export as u8 as f64);
        trace.set("input_nodes", nodes.len() as f64);
        // Pending SVG resource invalidations (Document::
        // InvalidatePendingSVGResources) are delivered by EmitLayoutMutations.
        let targeted = !state.paint_style_requires_export
            && !self.GetDocument().HasPendingSVGResourceInvalidations()
            && area_images.is_empty()
            && !nodes.is_empty()
            && nodes.iter().all(|&id| {
                self.EmitPaintInputs(id, interaction, |document, mutation| {
                    !engine.Apply(document, mutation).is_empty()
                })
            })
            && engine
                .Update(self.GetDocument(), Until::PaintInputs(PrePaintInputUpdate::PendingNodes))
                .updated;
        if targeted {
            return true;
        }
        for image in area_images {
            self.EmitGeometryInput(image, interaction, |document, mutation| {
                !engine.Apply(document, mutation).is_empty()
            });
        }
        self.EmitLayoutMutations(interaction, |document, mutation| {
            !engine.Apply(document, mutation).is_empty()
        });
        RecordLayoutDetachEffects(engine, self);
        engine
            .Update(self.GetDocument(), Until::PaintInputs(PrePaintInputUpdate::Document))
            .updated
    }

    fn UpdateAnimatedPaintInputs(&self, engine: &mut dyn layout::lifecycle::ILayoutEngine, nodes: &[u64]) -> bool {
        let _trace = browser_tracing::span("layout", "Document.UpdateAnimatedPaintInputs");
        if nodes.is_empty() {
            return false;
        }
        for &node_id in nodes {
            let mut applied = false;
            if !self.EmitPaintStyle(node_id, |document, mutation| {
                applied = !engine.Apply(document, mutation).is_empty();
            }) || !applied
            {
                return false;
            }
        }
        engine
            .Update(self.GetDocument(), Until::PaintInputs(PrePaintInputUpdate::AnimatedNodes))
            .updated
    }
}

/// Document::SetCompatibilityMode's value as LayoutView reads it
/// (Document::InQuirksMode / InLimitedQuirksMode).
fn LayoutCompatibilityModeOf(document: &Document) -> LayoutCompatibilityMode {
    match document.GetCompatibilityMode() {
        crate::persistent_document::CompatibilityMode::kNoQuirks => LayoutCompatibilityMode::kStandards,
        crate::persistent_document::CompatibilityMode::kLimitedQuirks => {
            LayoutCompatibilityMode::kLimitedQuirks
        }
        crate::persistent_document::CompatibilityMode::kQuirks => LayoutCompatibilityMode::kQuirks,
    }
}

/// The elements whose layout subtree a tree update or detach destroyed are
/// recorded on the Document's attribute lifecycle
/// (Element::DetachLayoutTree's effects).
fn RecordLayoutDetachEffects(engine: &mut dyn layout::lifecycle::ILayoutEngine, owner: &DOM) {
    let queue = owner.GetDocument().AttributeLifecycle();
    for id in engine.TakeDetachedElements() {
        queue.RecordElementLayoutDetached(id);
    }
}

/// Element::RecalcOwnStyle / Text::RecalcTextStyle -> LayoutObject::SetStyle
/// for one element and its text children: the element's ComputedStyle,
/// borrowed from its DOM owner, with the document resource bindings. Text
/// uses its resolved flat-tree parent's style, exactly as AppendChildren
/// does during attachment. Generated/flattened sources take the attachment
/// transaction instead.
fn EmitSetStyleWithTextChildren(
    owner: &DOM,
    node_id: u64,
    retain_layout_result: bool,
    mut receive: impl FnMut(&Document, LayoutMutation<'_>) -> bool,
) -> bool {
    use crate::persistent_document::{DOMNamespace, DOMNodeType};
    let document = owner.GetDocument();
    let Some(index) = document.FindNodeById(node_id) else {
        return false;
    };
    // StyleResolver::PropagateStyleToViewport ends in
    // `GetDocument().GetLayoutView()->SetStyle(new_viewport_style)`
    // (style_resolver.cc:3700-3704): the Document's LayoutView takes the
    // viewport style in place. Without a resident view Layout rejects it and
    // the whole-document attach creates the view with that style.
    if index == document.Root() {
        let Some(style) = document
            .ViewportStyle()
            .and_then(|style| unsafe { style.Get().as_ref() })
        else {
            return false;
        };
        let replaced_image_shader = None;
        let style_resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
        return receive(document, LayoutMutation::SetStyle {
            node_id,
            style,
            resources: &style_resources,
            retain_layout_result,
        });
    }
    let Some(resolved) = document.ResolvedStyleFor(index) else {
        return false;
    };
    if document.Node(index).Namespace() != DOMNamespace::kHTML
        || resolved.display_contents
        || !resolved.own_generates_box
        || resolved.first_letter.is_some()
        || resolved.marker.is_some()
    {
        return false;
    }
    let style = resolved.computed_style_owner.Get();
    let Some(style) = (unsafe { style.as_ref() }) else {
        return false;
    };
    let replaced_image_shader = None;
    let style_resources = layout::values::StyleResourceBindings::FromParts(&replaced_image_shader);
    if !receive(document, LayoutMutation::SetStyle {
        node_id,
        style,
        resources: &style_resources,
        retain_layout_result,
    }) {
        return false;
    }
    // Text::RecalcTextStyle (text.cc:429-452) for each text child: a Text
    // with a LayoutText takes the new style (the element's SetStyle above
    // already restyled the LayoutTexts attached under its object); a Text
    // without one stays unattached unless it needs reattachment, and for an
    // unchanged Text that is only NeedsWhitespaceLayoutObject, i.e. the new
    // style preserves breaks (text.cc:423-425,446-450). Collapsible
    // whitespace the attach suppressed (a flex, grid or table container, or
    // a block whose children are all blocks: Text::TextLayoutObjectIsNeeded,
    // text.cc:319-360) therefore never sends its element to the
    // layout-tree rebuild.
    let preserves_breaks = style.ShouldPreserveBreaks();
    for &child in super::persistent_tree_builder::AttachmentChildren(document, index).iter() {
        let node = document.Node(child);
        if node.Type() == DOMNodeType::kText
            && !node.Data().is_empty()
            && !receive(document, LayoutMutation::SetStyle {
                node_id: node.Id(),
                style,
                resources: &style_resources,
                retain_layout_result,
            })
            // The paint-only lifecycle keeps its strict form: a rejected
            // paint-only text update can also mean the change needs layout.
            && (retain_layout_result
                || preserves_breaks
                || !super::layout_object_tree_builder::contains_only_collapsible_whitespace(
                    node.Data(),
                ))
        {
            return false;
        }
    }
    true
}

/// Document::InvalidatePendingSVGResources (core/dom/document.cc:3279-3285),
/// run where Document::UpdateStyleAndLayoutTree runs it, after the layout
/// tree is current (document.cc:2797): the DOM-recorded SVG resource
/// invalidations, each delivered to the resource LayoutObject it names.
fn EmitPendingSVGResourceInvalidations(
    owner: &mut DOM,
    receive: &mut impl FnMut(&Document, LayoutMutation<'_>) -> bool,
) {
    if !owner.GetDocument().HasPendingSVGResourceInvalidations() {
        return;
    }
    let pending = owner.GetDocumentMut().TakePendingSVGResourceInvalidations();
    let mut trace = browser_tracing::span("layout", "DOM.InvalidatePendingSVGResources");
    trace.set("invalidations", pending.len() as f64);
    let document = owner.GetDocument();
    let mut applied = 0usize;
    for invalidation in &pending {
        applied += receive(document, LayoutMutation::SVGResourceInvalidation(invalidation)) as usize;
    }
    trace.set("applied", applied as f64);
}
