// Layout mutation admission and invalidation policy live outside the engine facade.
// LayoutEngine keeps stable public entry points while sampling resolves here.

use super::*;

pub(super) trait EngineMutation {
    fn geometry_input_matches(
        &self,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        element: &Option<crate::internal::layout_input::ElementData>,
    ) -> bool;
    fn apply_mutation(&mut self, mutation: LayoutMutation<'_>) -> bool;
}

fn retain_invalidated_layout_result(engine: &mut LayoutEngine) {
    if let Some(fragments) = engine.fragments.take() {
        engine.invalidated_fragments_ = Some(fragments);
    }
}

// Source: core/layout/layout_object.cc
// LayoutObject::InvalidateSubtreeLayoutForFontUpdates and
// core/layout/layout_text.cc
// LayoutText::InvalidateSubtreeLayoutForFontUpdates.
//
// A FontFallbackList invalidation is not a text-leaf-only invalidation. Every
// object whose computed Font observes the selector revision is invalidated,
// while LayoutText additionally discards its inline items. Keeping ancestors
// clean lets line reuse retain a provisional .notdef result after a contextual
// fallback query resolves without changing the catalog (for example, a second
// IME composition update that selects an already-open system face).
fn invalidate_contextual_font_fallbacks(tree: &mut LayoutObjectTree) -> (usize, usize) {
    let root = tree.RootMut() as *mut LayoutObject;
    let mut object = root;
    let mut objects = 0usize;
    let mut text_objects = 0usize;
    while !object.is_null() {
        let current = unsafe { &mut *object };
        let flow = DynamicTo::<LayoutBlockFlow>(object);
        if !flow.is_null() {
            unsafe { &mut *flow }.ClearInlineNodeData();
        }
        let text = DynamicTo::<LayoutText>(object);
        if !text.is_null() {
            let text = unsafe { &mut *text };
            text.InvalidateInlineItems();
            text.SetNeedsCollectInlines();
            text_objects += 1;
        }
        current.SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
            &raw const kFontsChanged,
        );
        objects += 1;
        object = current.NextInPreOrder(root);
    }
    (objects, text_objects)
}

impl EngineMutation for LayoutEngine {
    #[inline(never)]
    fn geometry_input_matches(
        &self,
        id: u64,
        style: &StyleComputedStyle,
        resources: &crate::style_projection::StyleResourceBindings<'_>,
        element: &Option<crate::internal::layout_input::ElementData>,
    ) -> bool {
        let mut trace =
            layout_invalidation::trace_span(layout_invalidation::TracePhase::GeometryInputMatches);
        trace.set("node_id", id as f64);
        let Some(tree) = self.tree_.as_ref() else {
            trace.set("tree_present", 0.0);
            return false;
        };
        trace.set("tree_present", 1.0);
        let root_needs_layout = tree.Root().NeedsLayout();
        trace.set("root_needs_layout", root_needs_layout as u8 as f64);
        if root_needs_layout {
            trace.set("matched", 0.0);
            return false;
        }
        let matched = tree.GeometryInputMatches(id, style, resources, element);
        trace.set("matched", matched as u8 as f64);
        matched
    }

    #[inline(never)]
    fn apply_mutation(&mut self, mutation: LayoutMutation<'_>) -> bool {
        // Wave E command families. These are the former direct engine
        // routes; they run before any retained bookkeeping is cleared so their
        // side effects match the direct call exactly.
        let mutation = match mutation {
            LayoutMutation::FormControl(mutation) => {
                return self.ApplyFormControlMutation(mutation);
            }
            LayoutMutation::EventRegistry(mutation) => {
                let changed = self.ApplyEventRegistryMutation(mutation);
                // EventHandlerRegistry marks the LayoutObject's hit-test
                // dirty bits; the next PrePaint reads them at its visit
                // (pre_paint_tree_walk.cc:418-436).
                PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
                return changed;
            }
            LayoutMutation::InvalidateLayoutForFontUpdates => {
                // Font responses completed after a layout pass. The next
                // layout rebinds the resident fonts (kFontsChanged in
                // PrepareTree); the result stays only as reuse input.
                retain_invalidated_layout_result(self);
                return true;
            }
            LayoutMutation::Scroll(ScrollMutation::UpdateScrollbarsHiddenIfOverlay {
                node_id,
                hidden,
            }) => {
                return self.UpdateScrollbarsHiddenIfOverlay(node_id, hidden);
            }
            LayoutMutation::Scroll(ScrollMutation::SetAutoscrollController(controller)) => {
                if let Some(tree) = &mut self.tree_ {
                    tree.SetAutoscrollController(&controller);
                }
                self.autoscroll_controller_ = Some(controller);
                return false;
            }
            LayoutMutation::Selection(mutation) => {
                return apply_selection_mutation(self, mutation);
            }
            LayoutMutation::Pointer(pointer) => return self.ApplyPointerMutation(pointer),
            mutation => mutation,
        };
        // A cancelled/restarted timer has no source mutation. Reject it before
        // clearing any retained paint/scroll/local-layout bookkeeping.
        if let LayoutMutation::PasswordEchoTimerFired(token) = &mutation {
            let text = self
                .tree_
                .as_ref()
                .and_then(|tree| tree.OutputNode(token.node_id))
                .map(|object| {
                    DynamicTo::<LayoutText>(object as *const LayoutObject as *mut LayoutObject)
                })
                .unwrap_or(std::ptr::null_mut());
            if text.is_null() || !unsafe { &*text }.PasswordEchoTimerMatches(*token) {
                return false;
            }
        }
        // EmitConstraints is deliberately unconditional at the DOM boundary:
        // compatibility mode is resolved there. Do not let an identical
        // value erase a valid local-layout hint on every frame.
        if let LayoutMutation::Constraints(space) = &mutation {
            let same = SameConstraints(&self.constraints_, space);
            let mut trace =
                layout_invalidation::trace_span(layout_invalidation::TracePhase::Constraints);
            trace.set("same", same as u8 as f64);
            trace.set(
                "scalars_same",
                SameConstraintScalars(&self.constraints_, space) as u8 as f64,
            );
            trace.set(
                "fonts_same",
                (self.constraints_.fonts == space.fonts) as u8 as f64,
            );
            trace.set(
                "font_queries_same",
                (self.constraints_.font_queries == space.font_queries) as u8 as f64,
            );
            trace.set(
                "image_geometry_same",
                SameImageCatalogGeometry(&self.constraints_.images, &space.images) as u8 as f64,
            );
            trace.set(
                "providers_same",
                (SameOptionalArc(&self.constraints_.hyphenation, &space.hyphenation)
                    && SameOptionalArc(&self.constraints_.phrase_break, &space.phrase_break)
                    && SameOptionalArc(&self.constraints_.text_transform, &space.text_transform)
                    && SameOptionalArc(
                        &self.constraints_.font_backend_factory,
                        &space.font_backend_factory,
                    )) as u8 as f64,
            );
            if same {
                return true;
            }
        }
        // Invalidation follows the mutation result below. Compatible SetStyle
        // updates keep source object identities, and rejected/no-op attachment
        // transactions must not discard their retained source state.
        if !matches!(&mutation, LayoutMutation::PaintInput { .. }) {
            self.pending_paint_ids_.clear();
            self.pending_inline_ink_ids_.clear();
        }
        if !matches!(
            &mutation,
            LayoutMutation::ScrollOffset { .. }
                | LayoutMutation::PaintStyle { .. }
                | LayoutMutation::PaintInput { .. }
        ) {
            if let Some(index) = self.scroll_paint_index_.take() {
                self.scroll_paint_index_spare_ = Some(index);
            }
            self.pending_scroll_ids_.clear();
            self.scroll_paint_index_replay_pending_ = false;
        }
        if !matches!(
            &mutation,
            LayoutMutation::SubtreeUpdate { .. }
                | LayoutMutation::SelectionPaint { .. }
                | LayoutMutation::EditingState(_)
        ) {
            self.pending_subtree_layout_id_ = None;
        }
        match mutation {
            LayoutMutation::Constraints(space) => {
                let document_image_environment_changed = self.constraints_.preferred_color_scheme
                    != space.preferred_color_scheme
                    || self.constraints_.device_pixel_ratio != space.device_pixel_ratio;
                if document_image_environment_changed {
                    if let Some(tree) = self.tree_.as_mut() {
                        let invalidated = tree.InvalidateDocumentImageClients(&space.images);
                        let mut trace = layout_invalidation::trace_span(
                            layout_invalidation::TracePhase::ImageInvalidation,
                        );
                        trace.set("document_image_clients", invalidated as f64);
                    }
                }
                // Resource notifications (ImageResourceObserver::ImageChanged,
                // canvas DidDraw, frame-view viewport/environment changes)
                // reach their LayoutObjects before Layout and fragment-local
                // Paint data population export PrePaint's dirty bits.
                if let Some(tree) = self.tree_.as_mut() {
                    let _scope = crate::internal::layout_pass_scope::LayoutPassScope::new(
                        &self.algorithms_,
                        &self.objects_,
                    );
                    tree.InvalidatePaintResourceClients(
                        &crate::internal::layout_object_builder::PaintResourceFacts::FromConstraintSpace(
                            &self.constraints_,
                        ),
                        &crate::internal::layout_object_builder::PaintResourceFacts::FromConstraintSpace(
                            space,
                        ),
                    );
                }
                self.shape_image_inputs_dirty_ |=
                    !SameShapeImageCatalog(&self.constraints_.images, &space.images);
                self.document_image_container_dirty_ |=
                    self.constraints_.document_image_container != space.document_image_container;
                self.constraints_ = space.clone();
                retain_invalidated_layout_result(self);
                true
            }
            LayoutMutation::FontFallbackChanged => {
                retain_invalidated_layout_result(self);
                let mut trace =
                    layout_invalidation::trace_span(layout_invalidation::TracePhase::FontFallbackChanged);
                let (objects, text_objects) = self
                    .tree_
                    .as_mut()
                    .map_or((0, 0), invalidate_contextual_font_fallbacks);
                trace.set("objects", objects as f64);
                trace.set("text_objects", text_objects as f64);
                objects != 0
            }
            LayoutMutation::TreeUpdate(update) => {
                let mut trace =
                    layout_invalidation::trace_span(layout_invalidation::TracePhase::TreeUpdate);
                retain_invalidated_layout_result(self);
                // DOM projection has always used a deferred construction font
                // resolver. Layout's boundary installs the current resources;
                // do not build a duplicate font catalog while creating inputs.
                let device_scale_factor = self.constraints_.device_pixel_ratio;
                let autoscroll_controller = &self.autoscroll_controller_;
                let tree = self.tree_.get_or_insert_with(|| {
                    let mut tree = LayoutObjectTree::new_with_factories(
                        &ConstraintSpace::default(),
                        &self.objects_,
                    );
                    if let Some(controller) = autoscroll_controller {
                        tree.SetAutoscrollController(controller);
                    }
                    tree
                });
                tree.Update(|tree| {
                    let mut attachment =
                        LayoutTreeUpdate::new_with_device_scale(tree, device_scale_factor);
                    update(&mut attachment);
                });
                let stats = tree.UpdateStats();
                trace.set("created", stats.created as f64);
                trace.set("reused", stats.reused as f64);
                trace.set("updated", stats.updated as f64);
                trace.set("removed", stats.removed as f64);
                trace.set("moved", stats.moved as f64);
                self.boundary_cache_.ClearTopology();
                self.tree_facts_ = None;
                self.tree_relations_dirty_ = true;
                self.targeted_font_objects_ = None;
                true
            }
            LayoutMutation::DetachDocumentLayoutTree => {
                // Document.cc3401-3404. Destruction uses the same source root,
                // derived LayoutObject virtuals, native scroll disposal and
                // child-before-parent detach identity queue as ordinary detach.
                let _scope = self.NativeScrollPassScope();
                self.fragments = None;
                self.invalidated_fragments_ = None;
                if let Some(mut tree) = self.tree_.take() {
                    if tree.HasRoot() {
                        let root = tree.RootMut();
                        if let Some(node) = unsafe { root.GetNode().as_mut() } {
                            node.SetLayoutObject(std::ptr::null_mut());
                        }
                        root.Destroy();
                    }
                    self.detached_document_elements_
                        .extend(tree.TakeDetachedElements());
                }
                self.scroll_paint_index_ = None;
                self.scroll_paint_index_spare_ = None;
                self.scroll_paint_index_replay_pending_ = false;
                self.boundary_cache_.Clear();
                self.tree_facts_ = None;
                self.tree_relations_dirty_ = true;
                self.targeted_font_objects_ = None;
                true
            }
            LayoutMutation::DetachElementLayoutTree {
                node_id,
                performing_reattach,
            } => {
                let _scope = self.NativeScrollPassScope();
                if !self
                    .tree_
                    .as_ref()
                    .is_some_and(|tree| tree.HasManagedInputForNode(node_id))
                {
                    return false;
                }
                retain_invalidated_layout_result(self);
                if !self
                    .tree_
                    .as_mut()
                    .unwrap()
                    .DetachElementLayoutTree(node_id, performing_reattach)
                {
                    return false;
                }
                self.boundary_cache_.ClearTopology();
                self.tree_facts_ = None;
                self.tree_relations_dirty_ = true;
                self.targeted_font_objects_ = None;
                true
            }
            LayoutMutation::RetainTree => {
                let mut trace = layout_reuse::retain_tree_span();
                let retained = self.tree_.as_ref().is_some_and(|tree| tree.HasRoot());
                trace.set("retained", retained as u8 as f64);
                retained
            }
            LayoutMutation::SubtreeUpdate {
                node_id,
                parent_id,
                update,
            } => {
                let mut trace =
                    layout_invalidation::trace_span(layout_invalidation::TracePhase::SubtreeUpdate);
                trace.set("node_id", node_id as f64);
                trace.set("had_fragments", self.fragments.is_some() as u8 as f64);
                let device_scale_factor = self.constraints_.device_pixel_ratio;
                let applied = self.tree_.as_mut().is_some_and(|tree| {
                    tree.UpdateSubtree(node_id, parent_id, |tree, parent| {
                        update(
                            &mut LayoutTreeUpdate::new_with_device_scale(tree, device_scale_factor),
                            parent,
                        );
                    })
                });
                if applied {
                    self.pending_subtree_layout_id_ =
                        match (self.pending_subtree_layout_id_, self.fragments.is_some()) {
                            (None, true) => Some(node_id),
                            (Some(previous), true) if previous == node_id => Some(node_id),
                            _ => {
                                self.fragments = None;
                                None
                            }
                        };
                    let stats = self.tree_.as_ref().unwrap().UpdateStats();
                    trace.set("created", stats.created as f64);
                    trace.set("reused", stats.reused as f64);
                    trace.set("updated", stats.updated as f64);
                    trace.set("removed", stats.removed as f64);
                    trace.set("moved", stats.moved as f64);
                    if stats.created != 0
                        || stats.updated != 0
                        || stats.removed != 0
                        || stats.moved != 0
                    {
                        let topology_changed =
                            stats.created != 0 || stats.removed != 0 || stats.moved != 0;
                        retain_invalidated_layout_result(self);
                        if topology_changed {
                            self.boundary_cache_.ClearTopology();
                        } else {
                            self.boundary_cache_.ClearUpdatedObjects();
                        }
                        self.tree_facts_ = None;
                        self.tree_relations_dirty_ = true;
                        self.targeted_font_objects_ = None;
                    }
                }
                trace.set(
                    "pending_subtree_layout",
                    self.pending_subtree_layout_id_.is_some() as u8 as f64,
                );
                trace.set("applied", applied as u8 as f64);
                applied
            }
            LayoutMutation::NodeInput {
                node_id,
                style,
                resources,
                element,
            } => {
                let mut trace =
                    layout_invalidation::trace_span(layout_invalidation::TracePhase::NodeInput);
                trace.set("node_id", node_id as f64);
                let input = crate::style_projection::BorrowComputedStyle(style, resources, None);
                let update = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.UpdateNodeInput(node_id, input, element));
                if let Some(update) = update.as_ref() {
                    RefreshCompatibleNodeInputCache(&mut self.boundary_cache_, update);
                    self.tree_facts_ = None;
                    if update.relations_changed {
                        retain_invalidated_layout_result(self);
                    }
                    self.tree_relations_dirty_ |= update.relations_changed;
                    trace.set("objects", update.objects.len() as f64);
                    trace.set("relations_changed", update.relations_changed as u8 as f64);
                    if let Some(targeted) = &mut self.targeted_font_objects_ {
                        for change in &update.objects {
                            if !targeted.contains(&change.object) {
                                targeted.push(change.object);
                            }
                        }
                    }
                }
                let applied = update.is_some();
                trace.set("applied", applied as u8 as f64);
                applied
            }
            LayoutMutation::PaintStyle {
                node_id,
                style,
                resources,
                clip_resource_version,
            } => {
                let mut trace = layout_commit::fragment_trace::span(
                    layout_commit::fragment_trace::TracePhase::PaintStyle,
                );
                trace.set(
                    "cached_objects_before",
                    self.boundary_cache_.objects.len() as f64,
                );
                let binding = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.UpdatePaintStyle(node_id, style, clip_resource_version));
                if let Some(binding) = binding.as_ref() {
                    RefreshCompatiblePaintCache(&mut self.boundary_cache_);
                    self.tree_facts_ = None;
                    if let Some(fragments) = &mut self.fragments {
                        let mut found = false;
                        let mut updated_opacity = 0.0f32;
                        let paint_style = crate::internal::boundary::paint_style_export::ExportStyleWithResourceBindings(
                                style,
                                binding.image_resource_id,
                                resources,
                                &binding.svg_clip_resources,
                            );
                        VisitMutablePaintInputs(fragments, &self.objects_, &mut |fragment| {
                            UpdateFragmentPaintStyle(fragment, node_id, &paint_style, &mut found);
                            if fragment.node_id == node_id {
                                updated_opacity = fragment.paint.style.opacity();
                            }
                        });
                        trace.set("fragment_opacity", updated_opacity as f64);
                        if !found {
                            self.fragments = None;
                            return false;
                        }
                    }
                }
                trace.set(
                    "cached_objects_after",
                    self.boundary_cache_.objects.len() as f64,
                );
                binding.is_some()
            }
            LayoutMutation::PaintInput {
                node_id,
                style,
                resources,
                element,
            } => {
                let mut trace = layout_commit::fragment_trace::span(
                    layout_commit::fragment_trace::TracePhase::PaintInput,
                );
                trace.set(
                    "cached_objects_before",
                    self.boundary_cache_.objects.len() as f64,
                );
                if self.fragments.is_none() {
                    return false;
                }
                let update = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.UpdatePaintInput(node_id, style, resources, element));
                if let Some(update) = update {
                    RefreshCompatiblePaintCache(&mut self.boundary_cache_);
                    self.tree_facts_ = None;
                    self.pending_paint_ids_.extend(update.sources);
                    self.pending_inline_ink_ids_
                        .extend(update.inline_ink_changes);
                    trace.set(
                        "cached_objects_after",
                        self.boundary_cache_.objects.len() as f64,
                    );
                    true
                } else {
                    false
                }
            }
            LayoutMutation::ReplaceTree(mut tree) => {
                if let Some(controller) = &self.autoscroll_controller_ {
                    tree.SetAutoscrollController(controller);
                }
                self.boundary_cache_.Clear();
                self.tree_facts_ = None;
                self.fragments = None;
                self.invalidated_fragments_ = None;
                self.tree_ = Some(tree);
                self.tree_relations_dirty_ = true;
                self.targeted_font_objects_ = None;
                true
            }
            LayoutMutation::ScrollOffset {
                node_id,
                offset,
                scroll_type,
            } => {
                self.fragments = None;
                let applied = self
                    .tree_
                    .as_mut()
                    .is_some_and(|tree| tree.UpdateScrollOffset(node_id, offset, scroll_type));
                if applied {
                    self.pending_scroll_ids_.insert(node_id);
                }
                applied
            }
            LayoutMutation::EditingNodeFacts { node_id, facts } => {
                if let Some(object) = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.OutputNodeMut(node_id))
                {
                    crate::layout_engine::LayoutTreeUpdate::SetEditingNodeFacts(object, facts);
                    true
                } else {
                    false
                }
            }
            LayoutMutation::PasswordEchoTimerFired(token) => {
                let _scope = self.NativeScrollPassScope();
                let text = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.OutputNodeMut(token.node_id))
                    .map(|object| DynamicTo::<LayoutText>(object as *mut LayoutObject))
                    .unwrap_or(std::ptr::null_mut());
                if text.is_null() || !unsafe { &*text }.PasswordEchoTimerMatches(token) {
                    return false;
                }
                retain_invalidated_layout_result(self);
                // Timer expiry uses LayoutText::ForceSetText, which marks the
                // native inline/layout/paint owners through its source path.
                unsafe { &mut *text }.PasswordEchoTimerFired(token)
            }
            LayoutMutation::Editing { node_id } => {
                retain_invalidated_layout_result(self);
                self.tree_
                    .as_mut()
                    .is_some_and(|tree| tree.InvalidateEditing(node_id))
            }
            LayoutMutation::SelectionPaint { node_id } => {
                let objects = self
                    .tree_
                    .as_mut()
                    .map(|tree| tree.InvalidateSelectionPaint(node_id))
                    .unwrap_or_default();
                let changed = !objects.is_empty();
                // The resident fragment Paint inputs are the canonical bridge
                // to Paint. Updating only LayoutObject invalidation bits leaves
                // a retained composition/selection display item reusable.
                self.RefreshSelectionPaintInputs(&objects);
                changed
            }
            LayoutMutation::EditingState(state) => {
                if let Some(tree) = &mut self.tree_ {
                    tree.SetEditingState(state);
                    true
                } else {
                    false
                }
            }
            // Wave E command families (returned above).
            LayoutMutation::FormControl(_)
            | LayoutMutation::EventRegistry(_)
            | LayoutMutation::InvalidateLayoutForFontUpdates
            | LayoutMutation::Scroll(_)
            | LayoutMutation::Selection(_)
            | LayoutMutation::Pointer(_) => {
                unreachable!("Wave E command mutations return before bookkeeping")
            }
        }
    }
}

// Wave E: selection. Exactly the former direct engine calls.
fn apply_selection_mutation(
    engine: &mut LayoutEngine,
    mutation: crate::layout_selection::SelectionMutation<'_>,
) -> bool {
    use crate::layout_selection::SelectionMutation;
    match mutation {
        SelectionMutation::CommitLayoutSelection { range, hidden } => {
            engine.CommitLayoutSelection(range, hidden)
        }
        SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint { node_id } => {
            engine.MarkSelectionEndpointPaintingLayerNeedsRepaint(node_id);
            false
        }
        SelectionMutation::InvalidateBlockCaretText { anchors } => {
            engine.InvalidateBlockCaretText(anchors);
            false
        }
        SelectionMutation::InvalidateTextOverflowLayoutForNode { node_id } => {
            engine.InvalidateTextOverflowLayoutForNode(node_id)
        }
        SelectionMutation::UpdateEditingNodeFactsForFocus { node_id, facts } => {
            engine.UpdateEditingNodeFactsForFocus(node_id, facts)
        }
        SelectionMutation::InvalidateDocumentMarkerPaint { id } => {
            engine.InvalidateDocumentMarkerPaint(id)
        }
        SelectionMutation::MomentarilyRevealLastTypedCharacterIfSecure {
            node_id,
            offset,
            settings,
            scheduler,
        } => engine.MomentarilyRevealLastTypedCharacterIfSecure(node_id, offset, settings, scheduler),
    }
}
