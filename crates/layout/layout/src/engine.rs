//! `layout::LayoutEngine`: the public face of the core LayoutNG engine.
//!
//! The wrapper owns the core engine by value (no extra indirection) and
//! forwards a chosen set of methods with `#[inline]`, so other engines see
//! only these entry points instead of the core engine's full method set.
//!
//! Doors: `Apply(LayoutMutation) -> LifecycleInvalidation` for every outside
//! input, `Update(Until) -> LayoutUpdateResult` for the layout lifecycle
//! (LocalFrameView::UpdateLayout), and `Query()` (crate::queries) for
//! borrowed reads.

use foundation::LifecycleInvalidation;
use layout_base::editing_state::LayoutEditingState;
use layout_base::layout_registry::LayoutRegistry;
use layout_base::fragment_tree::LayoutResultHandle;
use layout_base::layout_engine::{
    FormControlMutation, LayoutEngine as CoreLayoutEngine, LayoutMutation, LayoutPaintOutput,
    LayoutPaintScope, PaintCommitOutput, ScrollLayoutUpdate, ScrollMutation,
};
use layout_base::layout_selection::SelectionMutation;

/// Owns the resident LayoutObject tree, its constraints and published result
/// through the core engine. DOM supplies mutations; Paint consumes the
/// fragment output.
pub struct LayoutEngine {
    pub(crate) engine: CoreLayoutEngine,
}

/// Construction.
impl LayoutEngine {
    /// An empty engine over a registered algorithm set (see
    /// [`crate::CreateLayoutRegistry`]).
    #[inline]
    pub fn new(registry: &LayoutRegistry) -> Self {
        Self {
            engine: CoreLayoutEngine::new(registry),
        }
    }
}

/// The lifecycle target of [`LayoutEngine::Update`]: how far
/// LocalFrameView::UpdateLayout (local_frame_view.cc:854) carries the
/// resident tree for this caller. Chromium picks the same distinction through
/// the DocumentLifecycle target its caller passes
/// (LocalFrameView::UpdateLifecyclePhases(target_state), local_frame_view.cc:
/// 2315; Document::UpdateStyleAndLayout stops at kLayoutClean), plus the
/// retained scroll update, where a scroll offset change on a clean tree only
/// needs PrePaint's property update (PaintLayerScrollableArea::
/// UpdateScrollOffset -> SetNeedsPaintPropertyUpdate).
pub enum Until<'a> {
    /// DocumentLifecycle::kLayoutClean: Document::UpdateStyleAndLayout /
    /// UpdateStyleAndLayoutForNode (document.cc) for script and CSSOM
    /// geometry reads. Lays out when dirty and publishes geometry only;
    /// FragmentData is brought up to date by the next PrePaint.
    /// Replaces `UpdateLayout` / `UpdateLayoutIfNeeded`.
    LayoutClean,
    /// The layout step of the rendering lifecycle,
    /// LocalFrameView::UpdateLifecyclePhases(kPrePaintClean / kPaintClean)
    /// -> RunStyleAndLayoutLifecyclePhases (local_frame_view.cc:2786): lays
    /// out when dirty and publishes the result with its fragment-local Paint
    /// data for PrePaint. Replaces `Layout` / `LayoutIfNeeded`.
    PrePaint,
    /// A provisional pass that discovers host effects (system-font fallback
    /// misses) and publishes nothing; the native LayoutObjects keep its
    /// result for the final pass. Rechrom gap: Blink resolves fonts
    /// synchronously inside layout, so it has no such pass. Replaces
    /// `RunProvisionalLayoutWithoutPublication`.
    Provisional,
    /// The kLayoutClean exit after the last provisional pass found no more
    /// host effects: the settled resident LayoutResult becomes current
    /// without running layout again or exporting FragmentData (the
    /// `!NeedsLayout()` early return of LocalFrameView::UpdateLayout's
    /// callers). `updated` is false when the root has no settled result and
    /// the caller must run [`Until::LayoutClean`]. Replaces
    /// `FinishLayoutWithoutPaintPublication`.
    FinishProvisional,
    /// The retained scroll update on the published fragments. With
    /// `offset_only` on a layout-clean tree only the scroll geometry and,
    /// when `refresh_cull_rect`, the CullRectUpdater baseline are refreshed
    /// (PaintLayerScrollableArea::UpdateScrollOffset ->
    /// SetNeedsPaintPropertyUpdate; no LocalFrameView::UpdateLayout runs).
    /// Otherwise layout runs (LocalFrameView::UpdateLayout) and `fragments`
    /// is republished if the root LayoutResult changed. The outcome is
    /// [`LayoutUpdateResult::scroll`]; `None` means the engine refused it.
    /// Replaces `UpdateScrollLayout`.
    Scroll {
        fragments: &'a mut LayoutResultHandle,
        offset_only: bool,
        refresh_cull_rect: bool,
    },
}

/// What [`LayoutEngine::Update`] did.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LayoutUpdateResult {
    /// `LayoutClean` / `PrePaint`: layout or its published output advanced;
    /// false means the resident result still describes the current inputs
    /// (LayoutView::UpdateLayout's clean early return). `Provisional`:
    /// always true. `FinishProvisional`: the settled result became current.
    /// `Scroll`: the engine accepted the scroll update (`scroll.is_some()`).
    pub updated: bool,
    /// `Until::Scroll` only: retained geometry or a refreshed layout.
    pub scroll: Option<ScrollLayoutUpdate>,
}

impl LayoutUpdateResult {
    #[inline]
    fn Updated(updated: bool) -> Self {
        Self {
            updated,
            scroll: None,
        }
    }
}

/// Mutation door: boundary 3 (Style/DOM -> Layout) and every other outside
/// input. `LayoutMutation::TreeUpdate` lends Layout's tree builder for one
/// synchronous attach transaction.
impl LayoutEngine {
    /// Apply one outside input in place on the resident LayoutObjects
    /// (each owner marks its own dirty bits, as Blink's LayoutObject does)
    /// and report the lifecycle phases it made dirty. An empty value means
    /// the engine rejected the input (no resident owner, unchanged state, a
    /// cancelled timer), so a caller that offered an incremental update
    /// falls back to its complete one.
    #[inline]
    pub fn Apply(&mut self, mutation: LayoutMutation<'_>) -> LifecycleInvalidation {
        let invalidation = MutationInvalidation(&mutation);
        if self.engine.ApplyMutation(mutation) {
            invalidation
        } else {
            LifecycleInvalidation::NONE
        }
    }

    /// Elements whose layout subtree a document detach destroyed.
    #[inline]
    pub fn TakeDetachedElements(&mut self) -> Vec<u64> {
        self.engine.TakeDetachedElements()
    }
}

/// The phases an accepted mutation makes dirty, by the Blink call each
/// variant stands for.
fn MutationInvalidation(mutation: &LayoutMutation<'_>) -> LifecycleInvalidation {
    match mutation {
        // LocalFrameView::SetLayoutSize / ViewportSizeChanged and the frame's
        // environment inputs -> LayoutView::SetNeedsLayout
        // (local_frame_view.cc).
        LayoutMutation::Constraints(_) => LifecycleInvalidation::LAYOUT,
        // FontFallbackList invalidation -> Document::FontsNeedUpdate ->
        // LayoutObject::SetNeedsLayoutAndIntrinsicWidthsRecalc on shaped text
        // (font_face_cache.cc, layout_text.cc InvalidateSubtreeLayoutForFontUpdates).
        LayoutMutation::FontFallbackChanged => LifecycleInvalidation::LAYOUT,
        // Document::UpdateStyleAndLayoutTree -> Element::RebuildLayoutTree ->
        // ReattachLayoutTree = DetachLayoutTree + AttachLayoutTree
        // (element.cc); RetainTree is the clean rebuild, the detach variants
        // are Document::Shutdown / Element::DetachLayoutTree, ReplaceTree a
        // fixture's complete attach. Attachment leaves layout dirty.
        LayoutMutation::TreeUpdate(_)
        | LayoutMutation::RetainTree
        | LayoutMutation::DetachDocumentLayoutTree
        | LayoutMutation::DetachElementLayoutTree { .. }
        | LayoutMutation::SubtreeUpdate { .. }
        | LayoutMutation::ReplaceTree(_) => LifecycleInvalidation::LAYOUT,
        // LayoutObject::SetStyle with a layout StyleDifference
        // (layout_object.cc).
        LayoutMutation::NodeInput { .. } => LifecycleInvalidation::LAYOUT,
        // LayoutObject::SetStyle with a paint-only StyleDifference ->
        // SetShouldDoFullPaintInvalidation / SetNeedsPaintPropertyUpdate
        // (layout_object.cc).
        LayoutMutation::PaintStyle { .. } | LayoutMutation::PaintInput { .. } => {
            LifecycleInvalidation::PAINT
        }
        // ScrollableArea::SetScrollOffset ->
        // PaintLayerScrollableArea::UpdateScrollOffset
        // (paint_layer_scrollable_area.cc).
        LayoutMutation::ScrollOffset { .. } => LifecycleInvalidation::SCROLL_OFFSET,
        // TextControlElement / editing text change ->
        // LayoutObject::SetNeedsLayoutAndIntrinsicWidthsRecalc.
        LayoutMutation::Editing { .. } => LifecycleInvalidation::LAYOUT,
        // Editing metadata the LayoutObject reads (Node::CanStartSelection,
        // IsEditable) changed without geometry; the next frame repaints
        // carets and selection.
        LayoutMutation::EditingNodeFacts { .. } | LayoutMutation::EditingState(_) => {
            LifecycleInvalidation::VISUAL_UPDATE
        }
        // LayoutSelection::SetSelectionStatus ->
        // LayoutObject::SetShouldInvalidateSelection (layout_selection.cc).
        LayoutMutation::SelectionPaint { .. } => LifecycleInvalidation::PAINT,
        // LayoutText::PasswordEchoTimerFired -> ForceSetText (layout_text.cc).
        LayoutMutation::PasswordEchoTimerFired(_) => LifecycleInvalidation::LAYOUT,
        LayoutMutation::FormControl(mutation) => match mutation {
            // PasswordInputType::CapsLockStateMayHaveChanged ->
            // SetShouldDoFullPaintInvalidation (password_input_type.cc:141-145).
            FormControlMutation::InvalidateInputCapsLockIndicatorPaint { .. } => {
                LifecycleInvalidation::PAINT
            }
            // LayoutObject::SetModifiedStyleOutsideStyleRecalc -> SetStyle.
            FormControlMutation::SetInputModifiedStyleOutsideStyleRecalc { .. } => {
                LifecycleInvalidation::LAYOUT
            }
        },
        // EventHandlerRegistry::NotifyHandlersChanged ->
        // LayoutObject::MarkBlockingWheelEventHandlerChanged /
        // MarkEffectiveAllowedTouchActionChanged (event_handler_registry.cc):
        // the owner marked its PrePaint bits and needs a frame.
        LayoutMutation::EventRegistry(_) => LifecycleInvalidation::VISUAL_UPDATE,
        LayoutMutation::Scroll(mutation) => match mutation {
            // ScrollableArea::SetScrollbarsHiddenIfOverlay ->
            // SetScrollbarNeedsPaintInvalidation (scrollable_area.cc).
            ScrollMutation::UpdateScrollbarsHiddenIfOverlay { .. } => {
                LifecycleInvalidation::VISUAL_UPDATE
            }
            // Page::GetAutoscrollController installation; never dirty.
            ScrollMutation::SetAutoscrollController(_) => LifecycleInvalidation::NONE,
        },
        LayoutMutation::Selection(mutation) => match mutation {
            // LayoutSelection::Commit (layout_selection.cc).
            SelectionMutation::CommitLayoutSelection { .. }
            // DocumentMarkerController -> SetShouldDoFullPaintInvalidation.
            | SelectionMutation::InvalidateDocumentMarkerPaint { .. }
            // FrameSelection painting-layer repaint and caret text
            // invalidation (frame_selection.cc, caret_display_item_client.cc).
            | SelectionMutation::MarkSelectionEndpointPaintingLayerNeedsRepaint { .. }
            | SelectionMutation::InvalidateBlockCaretText { .. } => LifecycleInvalidation::PAINT,
            // LayoutBlockFlow text-overflow ellipsis relayout on focus change.
            SelectionMutation::InvalidateTextOverflowLayoutForNode { .. }
            // LayoutText::MomentarilyRevealLastTypedCharacter -> SetText.
            | SelectionMutation::MomentarilyRevealLastTypedCharacterIfSecure { .. } => {
                LifecycleInvalidation::LAYOUT
            }
            // Editing facts the focused LayoutObject reads; caret repaint.
            SelectionMutation::UpdateEditingNodeFactsForFocus { .. } => {
                LifecycleInvalidation::VISUAL_UPDATE
            }
        },
        // ScrollableArea::FadeOverlayScrollbarsTimerFired /
        // PaintLayerScrollableArea::SetInResizeMode: scrollbar part repaint.
        LayoutMutation::Pointer(_) => LifecycleInvalidation::VISUAL_UPDATE,
    }
}

/// Lifecycle door: LocalFrameView::UpdateLayout up to the caller's target.
impl LayoutEngine {
    #[inline]
    pub fn Update(&mut self, until: Until<'_>) -> LayoutUpdateResult {
        match until {
            Until::LayoutClean => LayoutUpdateResult::Updated(self.engine.UpdateLayoutIfNeeded()),
            Until::PrePaint => LayoutUpdateResult::Updated(self.engine.LayoutIfNeeded()),
            Until::Provisional => {
                self.engine.RunProvisionalLayoutWithoutPublication();
                LayoutUpdateResult::Updated(true)
            }
            Until::FinishProvisional => {
                LayoutUpdateResult::Updated(self.engine.FinishLayoutWithoutPaintPublication())
            }
            Until::Scroll {
                fragments,
                offset_only,
                refresh_cull_rect,
            } => {
                let scroll = self
                    .engine
                    .UpdateScrollLayout(fragments, offset_only, refresh_cull_rect);
                LayoutUpdateResult {
                    updated: scroll.is_some(),
                    scroll,
                }
            }
        }
    }
}

/// Paint: boundary 4 (Layout -> Paint). Paint output, its call-scoped
/// virtual-dispatch scope, and the commit points Page drives.
impl LayoutEngine {
    #[inline]
    pub fn PaintScope(&self) -> LayoutPaintScope<'_> {
        self.engine.PaintScope()
    }

    #[inline]
    pub fn TakePaintOutput(&mut self) -> Option<LayoutPaintOutput> {
        self.engine.TakePaintOutput()
    }

    #[inline]
    pub fn ReturnPrePaintOutput(&mut self, layout: LayoutPaintOutput) {
        self.engine.ReturnPrePaintOutput(layout)
    }

    #[inline]
    pub fn TakePublishedPaintOutput(&mut self, fragments: LayoutResultHandle) -> LayoutPaintOutput {
        self.engine.TakePublishedPaintOutput(fragments)
    }

    #[inline]
    pub fn RefreshOutputPrePaintInputs(&mut self, output: &mut LayoutPaintOutput) {
        self.engine.RefreshOutputPrePaintInputs(output)
    }

    #[inline]
    pub fn CommitPaint<P: PaintCommitOutput>(
        &mut self,
        layout: LayoutPaintOutput,
        paint: P,
        editing: Option<&LayoutEditingState>,
    ) -> (LayoutResultHandle, P::Artifact) {
        self.engine.CommitPaint(layout, paint, editing)
    }

    #[inline]
    pub fn CommitRetainedPaint(&mut self, layout: LayoutPaintOutput) -> LayoutResultHandle {
        self.engine.CommitRetainedPaint(layout)
    }

    #[inline]
    pub fn PublishPaintData(&mut self) -> bool {
        self.engine.PublishPaintData()
    }

    #[inline]
    pub fn RefreshTargetedPaintData(&mut self) -> bool {
        self.engine.RefreshTargetedPaintData()
    }

    #[inline]
    pub fn RefreshTargetedPaintInputs(&mut self) -> bool {
        self.engine.RefreshTargetedPaintInputs()
    }

    #[inline]
    pub fn GetLayoutResult(&self) -> Option<&LayoutResultHandle> {
        self.engine.GetLayoutResult()
    }

    #[inline]
    pub fn TakeLayoutResult(&mut self) -> Option<LayoutResultHandle> {
        self.engine.TakeLayoutResult()
    }

    #[inline]
    pub fn AdoptPublishedLayoutResult(&mut self, fragments: LayoutResultHandle) {
        self.engine.AdoptPublishedLayoutResult(fragments)
    }

    #[inline]
    pub fn ReleaseLayoutResult(&mut self) {
        self.engine.ReleaseLayoutResult()
    }
}
