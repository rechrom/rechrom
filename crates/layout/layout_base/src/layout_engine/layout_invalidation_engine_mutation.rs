// Layout mutation admission and invalidation policy live outside the engine facade.
// LayoutEngine keeps stable public entry points while sampling resolves here.

use super::*;
use crate::internal::layout_object_builder::ChildLayoutTreeUpdate;

impl LayoutEngine {
    // core/css/style_engine.cc:865-950. Run after the last attachment and
    // before deciding whether the resident geometry can be reused.
    pub(super) fn UpdateCounters(&mut self) {
        let Some(tree) = self.tree_.as_mut() else { return };
        if !tree.TakeCountersChanged() || !tree.HasRoot() {
            return;
        }
        let Some(document) = document_lease::LeasedDocument() else { return };
        let view = DynamicTo::<crate::internal::layout_view::LayoutView>(tree.Root());
        if !unsafe { view.as_ref() }.is_some_and(|view| view.HasLayoutCounters()) {
            return;
        }
        let Some(root) = document.DocumentElement() else { return };
        let _heap = LayoutHeapScope::new();
        let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        let counters = counters_attachment_context::CountersAttachmentContext::new(
            self.registry_.objects.list.as_deref(),
        );
        if counters.Update(document.LiveNodeAt(root)) {
            // A local edit can change a later sibling's text and advance.
            // The previous subtree and font targets no longer bound the work.
            self.pending_subtree_layout_id_ = None;
            self.targeted_font_objects_ = None;
            self.tree_facts_ = None;
            retain_invalidated_layout_result(self);
        }
    }
}

fn retain_invalidated_layout_result(engine: &mut LayoutEngine) {
    engine.geometry_current_ = false;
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

impl LayoutEngine {
    #[inline(never)]
    pub(super) fn apply_mutation(&mut self, mutation: LayoutMutation<'_>) -> bool {
        // Wave E command families. These are the former direct engine
        // routes; they run before any retained bookkeeping is cleared so their
        // side effects match the direct call exactly.
        let mutation = match mutation {
            LayoutMutation::ResolveFirstLineStyles(resolve) => {
                // A targeted SetStyle rejects objects with first-line
                // variants. Only an attachment can change their parentage
                // or the styles the variants were resolved against.
                if !self.tree_relations_dirty_ {
                    return false;
                }
                let Some(tree) = self.tree_.as_mut() else { return false };
                if !tree.HasRoot() || !tree.MayHaveFirstLineStyles() {
                    return false;
                }
                let mut heap = LayoutHeapScope::new();
                heap.DeferCollection();
                let _scope = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
                return tree.ResolveFirstLineStyles(resolve);
            }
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
            LayoutMutation::Scroll(mutation) => {
                return self.ScrollEngineMut().is_some_and(|(engine, pass)| engine.Apply(pass, mutation));
            }
            // Blink core/editing/layout_selection.cc:948-972. Binding the
            // FrameSelection owner does not change fragment identities or
            // scroll geometry. Commit still invalidates the affected selection
            // paint separately. Keep pending paint and scroll updates intact.
            LayoutMutation::EditingState(state) => {
                let Some(tree) = &mut self.tree_ else {
                    return false;
                };
                tree.SetEditingState(state);
                return true;
            }
            LayoutMutation::Selection(mutation) => {
                return self.SelectionEngineMut().is_some_and(|(engine, pass)| engine.Apply(pass, mutation));
            }
            LayoutMutation::Pointer(pointer) => return self.PointerEngine().is_some_and(|(engine, pass)| engine.Apply(pass, pointer)),
            LayoutMutation::SVGResourceInvalidation(invalidation) => {
                return apply_svg_resource_invalidation(self, invalidation);
            }
            LayoutMutation::CustomScrollbarStyles { request, styles } => {
                let applied = self.ApplyCustomScrollbarStyles(request, styles);
                self.last_custom_scrollbar_style_needs_layout_ = applied == Some(true);
                if applied == Some(true) {
                    // custom_scrollbar.cc:189-203: the box needs layout; the
                    // resident result stays only as reuse input, as for a
                    // font update (LayoutView::InvalidateSubtreeLayoutForFontUpdates).
                    retain_invalidated_layout_result(self);
                }
                return applied.is_some();
            }
            // The frame's own facts. Each typed door is sent once by its
            // Blink writer, writes its field of Layout's FrameLayoutState in
            // place and invalidates only the clients of that field.
            LayoutMutation::SetLayoutSize {
                available_size,
                viewport,
            } => return self.apply_layout_size(available_size, viewport),
            LayoutMutation::PageStyleChanged if self.frame_state_.print_params.is_none() => {
                return false;
            }
            LayoutMutation::PageStyleChanged | LayoutMutation::SetPrintParams(_) => {
                if let LayoutMutation::SetPrintParams(params) = mutation {
                    if self.frame_state_.print_params == params {
                        return false;
                    }
                    Rc::make_mut(&mut self.frame_state_).print_params = params;
                }
                // The paper can stay the same size while its printable
                // region changes. The root must reconsider all page boxes.
                if let Some(tree) = self.tree_.as_mut().filter(|tree| tree.HasRoot()) {
                    tree.RootMut().SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation(
                        &raw const crate::internal::layout_invalidation_reason::kStyleChange,
                    );
                }
                return self.frame_input_needs_layout();
            }
            LayoutMutation::SetFrameEnvironment(environment) => {
                return self.apply_frame_environment(environment);
            }
            LayoutMutation::CompatibilityModeChanged(mode) => {
                // Document::SetCompatibilityMode (document.cc): quirks
                // decisions are read during layout (LayoutBox::
                // ComputeLogicalHeight quirks, line-height quirks), so the
                // LayoutView needs layout; no paint client observes it.
                if self.frame_state_.compatibility_mode == mode {
                    return false;
                }
                Rc::make_mut(&mut self.frame_state_).compatibility_mode = mode;
                return self.frame_input_needs_layout();
            }
            LayoutMutation::FullscreenElementChanged {
                blocks_layout_view_scroll,
            } => {
                // Fullscreen::FullscreenElementChanged -> the LayoutView's
                // PaintLayerScrollableArea user-scrollability.
                if self.frame_state_.fullscreen_element_blocks_layout_view_scroll
                    == blocks_layout_view_scroll
                {
                    return false;
                }
                Rc::make_mut(&mut self.frame_state_)
                    .fullscreen_element_blocks_layout_view_scroll = blocks_layout_view_scroll;
                return self.frame_input_needs_layout();
            }
            LayoutMutation::ImagesChanged(images) => return self.apply_images_changed(images),
            LayoutMutation::SetBaseBackgroundColor(facts) => {
                if self.frame_state_.base_background == Some(facts) {
                    return false;
                }
                Rc::make_mut(&mut self.frame_state_).base_background = Some(facts);
                self.refresh_resident_document_resources(|resources| {
                    resources.base_background_color = facts.color;
                    resources.paints_opaque_base_background = facts.paints_opaque;
                    resources.should_clear_document_background = facts.clear;
                });
                return true;
            }
            LayoutMutation::CanvasesChanged(canvases) => {
                return self.apply_canvases_changed(canvases);
            }
            LayoutMutation::FontCatalogChanged => return self.refresh_font_catalog(),
            LayoutMutation::SetDocumentImageContainer(container) => {
                // SVGImage::SetContainerSize: the root LayoutSVGRoot takes
                // the new container (PrepareTree re-sizes it while
                // `document_image_container_dirty_`), and the view needs
                // layout.
                if self.frame_state_.document_image_container == container {
                    return false;
                }
                Rc::make_mut(&mut self.frame_state_).document_image_container = container;
                self.document_image_container_dirty_ = true;
                return self.frame_input_needs_layout();
            }
            LayoutMutation::SetRootBackgroundBehavior(applies) => {
                // A Document-class fact read by the root background
                // propagation at layout and paint publication.
                if self.frame_state_.should_apply_root_background_behavior == applies {
                    return false;
                }
                Rc::make_mut(&mut self.frame_state_).should_apply_root_background_behavior =
                    applies;
                return self.frame_input_needs_layout();
            }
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
        // Invalidation follows the mutation result below. Compatible SetStyle
        // updates keep source object identities, and rejected/no-op attachment
        // transactions must not discard their retained source state.
        let paint_only_set_style = matches!(
            &mutation,
            LayoutMutation::SetStyle {
                retain_layout_result: true,
                ..
            }
        );
        // A scroll offset is not a layout input and keeps the resident result
        // (see the ScrollOffset arm), so it keeps the result's pending
        // targeted paint refreshes too.
        let scroll_offset = matches!(&mutation, LayoutMutation::ScrollOffset { .. });
        if !paint_only_set_style && !scroll_offset {
            self.pending_paint_ids_.clear();
            self.pending_inline_ink_ids_.clear();
        }
        if !matches!(
            &mutation,
            LayoutMutation::ScrollOffset { .. } | LayoutMutation::PaintStyle { .. }
        ) && !paint_only_set_style
        {
            self.scroll_paint_cache_.Invalidate();
            self.pending_scroll_ids_.clear();
        }
        // A TreeUpdate transaction clears this per operation: every operation
        // but ReattachLayoutTree clears it first, and a transaction that runs
        // none (its LayoutView was resident) clears it on return.
        if !matches!(
            &mutation,
            LayoutMutation::TreeUpdate(_)
                | LayoutMutation::SelectionPaint { .. }
                | LayoutMutation::ScrollOffset { .. }
        ) {
            self.pending_subtree_layout_id_ = None;
        }
        match mutation {
            LayoutMutation::FontFallbackChanged => {
                retain_invalidated_layout_result(self);
                let mut trace =
                    crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::FontFallbackChanged);
                let (objects, text_objects) = self
                    .tree_
                    .as_mut()
                    .map_or((0, 0), invalidate_contextual_font_fallbacks);
                trace.set("objects", objects as f64);
                trace.set("text_objects", text_objects as f64);
                objects != 0
            }
            LayoutMutation::TreeUpdate(update) => {
                let mut transaction = LayoutTreeUpdate::new(self);
                update(&mut transaction);
                let (operations, changed) = transaction.Finish();
                // A transaction that found its LayoutView resident and ran no
                // operation consumed no attachment work; it ends a pending
                // subtree layout exactly as every non-reattach operation does.
                if operations == 0 {
                    self.pending_subtree_layout_id_ = None;
                }
                changed
            }
            LayoutMutation::SetStyle {
                node_id,
                style,
                resources,
                retain_layout_result: true,
            } => {
                let mut trace = crate::layout_commit::fragment_trace::span(
                    crate::layout_commit::fragment_trace::TracePhase::PaintInput,
                );
                trace.set(
                    "cached_objects_before",
                    self.boundary_cache_.objects.len() as f64,
                );
                if self.fragments.is_none() {
                    return false;
                }
                let update = self.registry_.paint.as_ref().and_then(|paint| {
                    paint.UpdateStyle(self.tree_.as_mut()?, node_id, style, resources)
                });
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
            LayoutMutation::SetStyle {
                node_id,
                style,
                resources,
                retain_layout_result: false,
            } => {
                let mut trace =
                    crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::NodeInput);
                trace.set("node_id", node_id as f64);
                let update = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.SetStyleForNode(node_id, style, resources));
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
            LayoutMutation::UpdateFromElement { node_id } => {
                let _scope = crate::internal::layout_pass_scope::LayoutPassScope::new(
                    &self.registry_.algorithms,
                    &self.registry_.objects,
                );
                let objects = self
                    .tree_
                    .as_mut()
                    .map(|tree| tree.UpdateFromElement(node_id))
                    .unwrap_or_default();
                if objects.is_empty() {
                    return false;
                }
                RefreshCompatiblePaintCache(&mut self.boundary_cache_);
                self.tree_facts_ = None;
                retain_invalidated_layout_result(self);
                true
            }
            LayoutMutation::PaintStyle {
                node_id,
                style,
                resources: _,
            } => {
                let mut trace = crate::layout_commit::fragment_trace::span(
                    crate::layout_commit::fragment_trace::TracePhase::PaintStyle,
                );
                trace.set(
                    "cached_objects_before",
                    self.boundary_cache_.objects.len() as f64,
                );
                let Some(tree) = self.tree_.as_mut() else {
                    return false;
                };
                let updated = tree.UpdatePaintStyle(node_id, style).is_some();
                if updated {
                    RefreshCompatiblePaintCache(&mut self.boundary_cache_);
                    self.tree_facts_ = None;
                    if let Some(fragments) = &mut self.fragments {
                        let Some(paint) = self.registry_.paint.as_ref() else {
                            return false;
                        };
                        let inputs = AnimatedPaintInputs { tree, fragments, node_id };
                        let Some(rebound) = paint.UpdateAnimatedStyle(inputs, &self.registry_.objects) else {
                            self.fragments = None;
                            return false;
                        };
                        trace.set("bound_fragments", rebound as f64);
                        trace.set("sample_opacity", style.Opacity() as f64);
                    }
                    self.animated_paint_inputs_pending_ = true;
                }
                trace.set(
                    "cached_objects_after",
                    self.boundary_cache_.objects.len() as f64,
                );
                updated
            }
            LayoutMutation::ScrollOffset {
                node_id,
                offset,
                scroll_type,
            } => {
                // PaintLayerScrollableArea::UpdateScrollOffset
                // (core/paint/paint_layer_scrollable_area.cc:427-453 at
                // Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) marks
                // the box SetNeedsPaintPropertyUpdate and never invalidates
                // layout: the resident result stays published and only the
                // scroller's paint properties are refreshed later.
                let applied = self
                    .tree_
                    .as_mut()
                    .and_then(|tree| tree.UpdateScrollOffset(node_id, offset, scroll_type));
                if applied == Some(true) {
                    self.scrolled_ids_.insert(node_id);
                }
                applied.is_some()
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
            // Wave E command families and the environment doors (returned
            // above).
            LayoutMutation::SetLayoutSize { .. }
            | LayoutMutation::SetPrintParams(_)
            | LayoutMutation::PageStyleChanged
            | LayoutMutation::SetFrameEnvironment(_)
            | LayoutMutation::CompatibilityModeChanged(_)
            | LayoutMutation::FullscreenElementChanged { .. }
            | LayoutMutation::ImagesChanged(_)
            | LayoutMutation::SetBaseBackgroundColor(_)
            | LayoutMutation::CanvasesChanged(_)
            | LayoutMutation::FontCatalogChanged
            | LayoutMutation::SetDocumentImageContainer(_)
            | LayoutMutation::SetRootBackgroundBehavior(_)
            | LayoutMutation::FormControl(_)
            | LayoutMutation::EventRegistry(_)
            | LayoutMutation::InvalidateLayoutForFontUpdates
            | LayoutMutation::Scroll(_)
            | LayoutMutation::Selection(_)
            | LayoutMutation::EditingState(_)
            | LayoutMutation::Pointer(_)
            | LayoutMutation::SVGResourceInvalidation(_)
            | LayoutMutation::ResolveFirstLineStyles(_)
            | LayoutMutation::CustomScrollbarStyles { .. } => {
                unreachable!("Wave E command mutations return before bookkeeping")
            }
        }
    }
}

// The frame's own facts on Layout's FrameLayoutState. Blink keeps each on its
// owner (LocalFrameView layout size, Page device scale and Settings, Document
// compatibility mode, Fullscreen, ImageResourceContent, HTMLCanvasElement,
// FontCache) and its writer notifies the LayoutObjects that read it; here
// each typed `LayoutMutation` door writes its one field in place and
// invalidates the clients of that field. No door copies the whole state.

/// The value a door replaced, for the paint clients that compare it with the
/// new one (`InvalidatePaintResourceClients`).
enum PreviousFrameFact {
    Viewport(Option<crate::internal::layout_input::ViewportGeometry>),
    Environment {
        device_pixel_ratio: f64,
        preferred_color_scheme: u8,
        layout_zoom_factor: f64,
    },
    Images(Arc<[crate::internal::layout_input::PaintImage]>),
    Canvases(Arc<[paint_input_types::paint_resources::CanvasPaintResource]>),
    Fonts(font_engine::description::FontFaceCatalog),
}

impl LayoutEngine {
    /// A layout-affecting frame input changed: the retained per-pass
    /// bookkeeping is cleared and the resident result stops being current,
    /// as LocalFrameView::SetLayoutSizeInternal / Document::
    /// LayoutViewportWasResized mark the LayoutView for layout.
    fn frame_input_needs_layout(&mut self) -> bool {
        self.pending_paint_ids_.clear();
        self.pending_inline_ink_ids_.clear();
        self.scroll_paint_cache_.Invalidate();
        self.pending_scroll_ids_.clear();
        self.pending_subtree_layout_id_ = None;
        retain_invalidated_layout_result(self);
        true
    }

    /// Deliver the paint-client notifications for one replaced frame fact
    /// (ImageResourceObserver::ImageChanged, LayoutHTMLCanvas::
    /// InvalidatePaint, LocalFrameView::FrameRectsChanged, LayoutView::
    /// InvalidatePaintForViewAndDescendants) before Layout and the
    /// fragment-local Paint data population export PrePaint's dirty bits.
    fn notify_frame_fact_clients(&mut self, previous: PreviousFrameFact) {
        let Some(tree) = self.tree_.as_mut() else {
            return;
        };
        let _scope = crate::internal::layout_pass_scope::LayoutPassScope::new(
            &self.registry_.algorithms,
            &self.registry_.objects,
        );
        let state: &FrameLayoutState = &self.frame_state_;
        let after =
            crate::internal::layout_object_builder::PaintResourceFacts::FromFrameLayoutState(state);
        let mut before =
            crate::internal::layout_object_builder::PaintResourceFacts::FromFrameLayoutState(state);
        match &previous {
            PreviousFrameFact::Viewport(viewport) => before.viewport = *viewport,
            PreviousFrameFact::Environment {
                device_pixel_ratio,
                preferred_color_scheme,
                layout_zoom_factor,
            } => {
                before.device_pixel_ratio = *device_pixel_ratio;
                before.preferred_color_scheme = *preferred_color_scheme;
                before.layout_zoom_factor = *layout_zoom_factor;
            }
            PreviousFrameFact::Images(images) => before.images = &images[..],
            PreviousFrameFact::Canvases(canvases) => before.canvases = &canvases[..],
            PreviousFrameFact::Fonts(fonts) => before.fonts = fonts,
        }
        if let Some(paint) = &self.registry_.paint {
            paint.InvalidateResources(tree, &before, &after);
        } else {
            tree.InvalidateGeometryClients(&before, &after);
        }
    }

    /// `LayoutMutation::SetLayoutSize`: LocalFrameView::SetLayoutSizeInternal
    /// (core/frame/local_frame_view.cc:4075-4085). The LayoutView needs
    /// layout; the frame view's paint properties and fixed-attachment
    /// backgrounds observe a viewport change (LocalFrameView::
    /// FrameRectsChanged, local_frame_view.cc:602-612).
    fn apply_layout_size(
        &mut self,
        available_size: crate::internal::layout_input::Size,
        viewport: Option<crate::internal::layout_input::ViewportGeometry>,
    ) -> bool {
        if self.frame_state_.available_size == available_size
            && self.frame_state_.viewport == viewport
        {
            return false;
        }
        let state = Rc::make_mut(&mut self.frame_state_);
        state.available_size = available_size;
        let previous_viewport = std::mem::replace(&mut state.viewport, viewport);
        if previous_viewport != viewport {
            self.notify_frame_fact_clients(PreviousFrameFact::Viewport(previous_viewport));
        }
        self.frame_input_needs_layout()
    }

    /// `LayoutMutation::SetFrameEnvironment`: Page::SetDeviceScaleFactor and
    /// the Settings changes, fanned out to every frame. The Page shares one
    /// Arc, so the repeated fan-out is rejected by pointer identity; a new
    /// environment whose values Layout already reads keeps the result.
    fn apply_frame_environment(
        &mut self,
        environment: Arc<crate::internal::layout_input::FrameEnvironment>,
    ) -> bool {
        if self
            .frame_environment_
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &environment))
        {
            return false;
        }
        if self.frame_state_.MatchesFrameEnvironment(&environment) {
            self.frame_environment_ = Some(environment);
            return false;
        }
        let previous = PreviousFrameFact::Environment {
            device_pixel_ratio: self.frame_state_.device_pixel_ratio,
            preferred_color_scheme: self.frame_state_.preferred_color_scheme,
            layout_zoom_factor: self.frame_state_.layout_zoom_factor,
        };
        let document_image_environment_changed = self.frame_state_.preferred_color_scheme
            != environment.preferred_color_scheme
            || self.frame_state_.device_pixel_ratio != environment.device_pixel_ratio;
        let font_engine_changed = match (&self.frame_state_.font_engine, &environment.font_engine)
        {
            (Some(current), Some(next)) => !current.ptr_eq(next),
            (None, None) => false,
            _ => true,
        };
        Rc::make_mut(&mut self.frame_state_).ApplyFrameEnvironment(&environment);
        self.frame_environment_ = Some(environment);
        // SVGImage container environment: the document-image clients
        // re-resolve their per-container frames (dark mode, device scale).
        if document_image_environment_changed {
            if let (Some(paint), Some(tree)) = (&self.registry_.paint, &mut self.tree_) {
                let invalidated = paint.InvalidateDocumentImages(tree, &self.frame_state_.images);
                let mut trace = crate::layout_invalidation::trace_span(
                    crate::layout_invalidation::TracePhase::ImageInvalidation,
                );
                trace.set("document_image_clients", invalidated as f64);
            }
        }
        self.notify_frame_fact_clients(previous);
        // A new FontCache binding: the catalog Layout shapes against is the
        // new handle's.
        if font_engine_changed {
            self.refresh_font_catalog();
        }
        self.frame_input_needs_layout()
    }

    /// `LayoutMutation::FontCatalogChanged` (and a new FontCache binding):
    /// CSSFontSelector::FontsNeedUpdate -> Document::FontsNeedUpdate.
    /// Layout reads the canonical catalog from its own FontEngineHandle
    /// (the FontFaceId order shaped and paint output names); text clients
    /// recheck their faces and the LayoutView needs layout.
    fn refresh_font_catalog(&mut self) -> bool {
        let Some(handle) = self.frame_state_.font_engine.clone() else {
            return false;
        };
        let resolved = handle.with_mut(|engine| engine.ResolvedFaces());
        if resolved == self.frame_state_.fonts {
            return false;
        }
        let previous = std::mem::replace(&mut Rc::make_mut(&mut self.frame_state_).fonts, resolved);
        self.notify_frame_fact_clients(PreviousFrameFact::Fonts(previous));
        self.frame_input_needs_layout()
    }

    /// `LayoutMutation::ImagesChanged`: ImageResourceContent::NotifyObservers
    /// -> LayoutObject::ImageChanged (layout_image.cc:139-196). A change of
    /// an image's intrinsic geometry makes the image's LayoutObject need
    /// layout. A content-only change (new pixels, a new animation frame, the
    /// same geometry) invalidates only the clients' paint and installs the
    /// new catalog on the resident result, which keeps its geometry: Blink's
    /// LayoutImage::ImageChanged with an unchanged intrinsic size only calls
    /// SetShouldDoFullPaintInvalidation.
    fn apply_images_changed(&mut self, images: Arc<[crate::internal::layout_input::PaintImage]>) -> bool {
        if Arc::ptr_eq(&self.frame_state_.images, &images) {
            return false;
        }
        let needs_layout = !SameImageCatalogGeometry(&self.frame_state_.images, &images);
        self.last_images_change_needs_layout_ = needs_layout;
        let previous = std::mem::replace(&mut Rc::make_mut(&mut self.frame_state_).images, images);
        if needs_layout {
            // ShapeOutsideInfo observes its image's revision.
            self.shape_image_inputs_dirty_ |=
                !SameShapeImageCatalog(&previous, &self.frame_state_.images);
            self.notify_frame_fact_clients(PreviousFrameFact::Images(previous));
            return self.frame_input_needs_layout();
        }
        self.notify_frame_fact_clients(PreviousFrameFact::Images(previous));
        // The clients' dirty bits are read by the next PrePaint visit
        // (pre_paint_tree_walk.cc:418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        self.refresh_resident_document_resources(|resources| {
            resources.images = Arc::clone(&self.frame_state_.images);
        });
        true
    }

    /// `LayoutMutation::CanvasesChanged`: HTMLCanvasElement::DidDraw ->
    /// LayoutHTMLCanvas::InvalidatePaint (layout_html_canvas.cc:99-112). A
    /// new front buffer never changes layout: only the canvas clients'
    /// paint is invalidated, and the resident result paints with the new
    /// catalog.
    fn apply_canvases_changed(
        &mut self,
        canvases: Arc<[paint_input_types::paint_resources::CanvasPaintResource]>,
    ) -> bool {
        if Arc::ptr_eq(&self.frame_state_.canvases, &canvases) {
            return false;
        }
        let previous =
            std::mem::replace(&mut Rc::make_mut(&mut self.frame_state_).canvases, canvases);
        self.notify_frame_fact_clients(PreviousFrameFact::Canvases(previous));
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        self.refresh_resident_document_resources(|resources| {
            resources.canvases = Arc::clone(&self.frame_state_.canvases);
        });
        true
    }

    /// The resident Paint publication's document resources follow a
    /// resource-only input change in place (the Document / LocalFrameView
    /// facts Blink's painters read live); the result's geometry and
    /// FragmentData stay. A layout-only publication carries no catalogs.
    fn refresh_resident_document_resources(
        &self,
        mut update: impl FnMut(&mut crate::fragment_tree::PaintResources),
    ) {
        if let (Some(paint), Some(fragments)) = (&self.registry_.paint, &self.fragments) {
            paint.UpdateResources(fragments, &mut update);
        }
    }

    /// Whether the last accepted `ImagesChanged` needed layout (the image
    /// geometry changed) rather than only paint.
    pub fn LastImagesChangeNeedsLayout(&self) -> bool {
        self.last_images_change_needs_layout_
    }
}

// Document::InvalidatePendingSVGResources (core/dom/document.cc:3279-3285):
// the resource LayoutObject drops its caches and invalidates its clients in
// place (paint invalidation, paint property updates, marker layout). The
// resident result stays current unless a client now needs layout.
fn apply_svg_resource_invalidation(
    engine: &mut LayoutEngine,
    invalidation: &crate::internal::svg_resource_hooks::SVGResourceInvalidation,
) -> bool {
    if engine.tree_.is_none() {
        return false;
    }
    let Some(hooks) = engine.registry_.objects.svg.as_deref() else {
        return false;
    };
    let Some(document) = crate::layout_engine::document_lease::LeasedDocument() else {
        return false;
    };
    let applied = {
        let _scope = crate::internal::layout_pass_scope::LayoutPassScope::new(
            &engine.registry_.algorithms,
            &engine.registry_.objects,
        );
        hooks.ResourceInvalidation(document, invalidation)
    };
    if !applied {
        return false;
    }
    RefreshCompatiblePaintCache(&mut engine.boundary_cache_);
    engine.tree_facts_ = None;
    // The clients' dirty bits are read again by the next PrePaint visit.
    PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
    if engine
        .tree_
        .as_ref()
        .is_some_and(|tree| tree.Root().FrameViewNeedsLayout())
    {
        retain_invalidated_layout_result(engine);
    }
    true
}


// The operations of one `LayoutMutation::TreeUpdate` transaction. Blink's DOM
// calls these directly on the Node/Element/Document during
// Document::UpdateStyleAndLayoutTree and Document::Shutdown; each keeps the
// engine bookkeeping its former separate mutation performed.
impl LayoutTreeUpdate<'_> {
    /// Whether the document's LayoutView is resident (Document::GetLayoutView
    /// is non-null once Document::Initialize ran AttachLayoutTree,
    /// core/dom/document.cc:3292-3306). Layout knows its own residency; the
    /// DOM attaches the document only when it is absent or work is pending.
    pub fn HasLayoutView(&mut self) -> bool {
        let mut trace = crate::layout_reuse::retain_tree_span();
        let retained = self
            .engine
            .tree_
            .as_ref()
            .is_some_and(|tree| tree.HasRoot());
        trace.set("retained", retained as u8 as f64);
        retained
    }

    /// Text::UpdateTextLayoutObject runs while the previous inline data
    /// and frame facts are still live, before a subtree attachment starts.
    pub fn UpdateTextLayoutObject(&mut self, node_id: u64, value: &str) {
        let applied = self.engine.tree_.as_mut()
            .is_some_and(|tree| tree.UpdateTextLayoutObject(node_id, value));
        if applied {
            self.BeginOperation(false);
            retain_invalidated_layout_result(self.engine);
            self.changed = true;
        }
    }

    /// Document::AttachLayoutTree (core/dom/document.cc:3306) and
    /// StyleEngine::RebuildLayoutTree from the document root: attach the
    /// complete DOM through LayoutTreeBuilderForElement / ForText
    /// (core/dom/layout_tree_builder.cc). Against a resident tree the
    /// builder reconciles in place, keeping every compatible object identity.
    pub fn AttachLayoutTree(&mut self, attach: impl FnOnce(&mut LayoutTreeBuilder<'_>)) {
        self.BeginOperation(false);
        let engine = &mut *self.engine;
        let mut trace =
            crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::TreeUpdate);
        retain_invalidated_layout_result(engine);
        // DOM projection has always used a deferred construction font
        // resolver. Layout's boundary installs the current resources;
        // do not build a duplicate font catalog while creating inputs.
        let device_scale_factor = engine.frame_state_.device_pixel_ratio;
        let autoscroll_controller = &engine.autoscroll_controller_;
        let registry = &engine.registry_;
        let tree = engine.tree_.get_or_insert_with(|| {
            // Keep the deferred font resolver while retaining this frame's
            // allocator for the object tree and all future attachment updates.
            let construction = FrameLayoutState {
                object_tree_allocator: engine.frame_state_.object_tree_allocator.clone(),
                ..FrameLayoutState::new(engine.frame_state_.font_components.clone())
            };
            let mut tree = LayoutObjectTree::from_registry(&construction, Arc::clone(registry));
            if let Some(controller) = autoscroll_controller {
                tree.SetAutoscrollController(controller);
            }
            tree
        });
        tree.Update(|tree| {
            let mut attachment = LayoutTreeBuilder::new_with_device_scale(tree, device_scale_factor);
            attach(&mut attachment);
        });
        let stats = tree.UpdateStats();
        trace.set("created", stats.created as f64);
        trace.set("reused", stats.reused as f64);
        trace.set("updated", stats.updated as f64);
        trace.set("removed", stats.removed as f64);
        trace.set("moved", stats.moved as f64);
        engine.boundary_cache_.ClearTopology();
        engine.tree_facts_ = None;
        engine.tree_relations_dirty_ = true;
        engine.targeted_font_objects_ = None;
        self.changed = true;
    }

    /// Element::RebuildLayoutTree -> Element::ReattachLayoutTree
    /// (core/dom/element.cc): detach the dirty element's subtree and attach
    /// it again under its parent's LayoutObject through the
    /// LayoutTreeBuilder. The parent is borrowed only for this synchronous
    /// callback. Returns false, with the tree unchanged, when the parent has
    /// no resident attachment context; the DOM then widens the root.
    pub fn ReattachLayoutTree(
        &mut self,
        node_id: u64,
        parent_id: u64,
        attach: impl FnOnce(&mut LayoutTreeBuilder<'_>, &mut LayoutObject),
    ) -> bool {
        self.UpdateLayoutSubtree(node_id, parent_id, None, attach)
    }

    /// Element::RebuildLayoutTree (core/dom/element.cc:6096-6116,6140-6186).
    /// Borrow the element itself when only its child list needs rebuilding.
    pub fn RebuildChildrenLayoutTrees(
        &mut self,
        node_id: u64,
        parent_id: u64,
        style: &StyleComputedStyle,
        can_visit: &dyn Fn(u64, &StyleComputedStyle) -> bool,
        attach: impl FnOnce(&mut LayoutTreeBuilder<'_>, &mut LayoutObject),
    ) -> bool {
        self.UpdateLayoutSubtree(
            node_id, parent_id, Some(ChildLayoutTreeUpdate { style, can_visit }), attach,
        )
    }

    fn UpdateLayoutSubtree(
        &mut self,
        node_id: u64,
        parent_id: u64,
        children: Option<ChildLayoutTreeUpdate<'_>>,
        attach: impl FnOnce(&mut LayoutTreeBuilder<'_>, &mut LayoutObject),
    ) -> bool {
        self.BeginOperation(true);
        let engine = &mut *self.engine;
        let mut trace =
            crate::layout_invalidation::trace_span(crate::layout_invalidation::TracePhase::SubtreeUpdate);
        trace.set("node_id", node_id as f64);
        trace.set("had_fragments", engine.fragments.is_some() as u8 as f64);
        let device_scale_factor = engine.frame_state_.device_pixel_ratio;
        let applied = engine.tree_.as_mut().is_some_and(|tree| {
            let build = |tree: &mut LayoutObjectTree, parent: &mut LayoutObject| {
                attach(
                    &mut LayoutTreeBuilder::new_with_device_scale(tree, device_scale_factor),
                    parent,
                );
            };
            if let Some(children) = children {
                tree.RebuildChildrenLayoutTrees(node_id, parent_id, children, build)
            } else {
                tree.UpdateSubtree(node_id, parent_id, build)
            }
        });
        if applied {
            engine.geometry_current_ = false;
            engine.pending_subtree_layout_id_ =
                match (engine.pending_subtree_layout_id_, engine.fragments.is_some()) {
                    (None, true) => {
                        dom_node::document_lifecycle::DocumentLifecycle::TraceInvalidateLayout(node_id);
                        Some(node_id)
                    }
                    (Some(previous), true) if previous == node_id => Some(node_id),
                    _ => {
                        engine.fragments = None;
                        None
                    }
                };
            let stats = engine.tree_.as_ref().unwrap().UpdateStats();
            trace.set("created", stats.created as f64);
            trace.set("reused", stats.reused as f64);
            trace.set("updated", stats.updated as f64);
            trace.set("removed", stats.removed as f64);
            trace.set("moved", stats.moved as f64);
            if stats.created != 0 || stats.updated != 0 || stats.removed != 0 || stats.moved != 0
            {
                let topology_changed = stats.created != 0 || stats.removed != 0 || stats.moved != 0;
                retain_invalidated_layout_result(engine);
                if topology_changed {
                    engine.boundary_cache_.ClearTopology();
                } else {
                    engine.boundary_cache_.ClearUpdatedObjects();
                }
                engine.tree_facts_ = None;
                engine.tree_relations_dirty_ = true;
                engine.targeted_font_objects_ = None;
            }
        }
        trace.set(
            "pending_subtree_layout",
            engine.pending_subtree_layout_id_.is_some() as u8 as f64,
        );
        trace.set("applied", applied as u8 as f64);
        self.changed |= applied;
        applied
    }

    /// Node::DetachLayoutTree (core/dom/node.cc, Element::DetachLayoutTree in
    /// core/dom/element.cc): destroy this element's resident subtree now; a
    /// later AttachLayoutTree may recreate it. `performing_reattach` is
    /// Blink's AttachContext/DetachContext flag of the same name.
    pub fn DetachLayoutTree(&mut self, node_id: u64, performing_reattach: bool) -> bool {
        self.BeginOperation(false);
        let engine = &mut *self.engine;
        let _scope = engine.NativeScrollPassScope();
        if !engine
            .tree_
            .as_ref()
            .is_some_and(|tree| tree.HasManagedInputForNode(node_id))
        {
            return false;
        }
        retain_invalidated_layout_result(engine);
        if !engine
            .tree_
            .as_mut()
            .unwrap()
            .DetachElementLayoutTree(node_id, performing_reattach)
        {
            return false;
        }
        engine.boundary_cache_.ClearTopology();
        engine.tree_facts_ = None;
        engine.tree_relations_dirty_ = true;
        engine.targeted_font_objects_ = None;
        self.changed = true;
        true
    }

    /// Document::Shutdown -> Document::DetachLayoutTree
    /// (core/dom/document.cc:3315-3428): destroy the LayoutView and the
    /// whole resident tree. Destruction uses the same source root, derived
    /// LayoutObject virtuals, native scroll disposal and child-before-parent
    /// detach identity queue as ordinary detach.
    pub fn DetachDocumentLayoutTree(&mut self) {
        self.BeginOperation(false);
        let engine = &mut *self.engine;
        let _scope = engine.NativeScrollPassScope();
        engine.geometry_current_ = false;
        engine.fragments = None;
        engine.invalidated_fragments_ = None;
        if let Some(mut tree) = engine.tree_.take() {
            if tree.HasRoot() {
                // LayoutObject::Destroy clears Node::layout_object_ of the
                // real node it stands for.
                tree.RootMut().Destroy();
            }
            engine
                .detached_document_elements_
                .extend(tree.TakeDetachedElements());
        }
        engine.scroll_paint_cache_ = Default::default();
        engine.boundary_cache_.Clear();
        engine.tree_facts_ = None;
        engine.tree_relations_dirty_ = true;
        engine.targeted_font_objects_ = None;
        self.changed = true;
    }

    // Each former tree mutation except the subtree reattach ended a pending
    // subtree layout before it ran; keep that order per operation.
    fn BeginOperation(&mut self, reattach: bool) {
        self.operations += 1;
        if !reattach {
            self.engine.pending_subtree_layout_id_ = None;
        }
    }
}
