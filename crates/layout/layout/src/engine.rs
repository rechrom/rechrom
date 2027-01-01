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
use layout_base::layout_registry::LayoutRegistry;
use layout_base::layout_engine::{
    DocumentLease, FormControlMutation, LayoutDocument, LayoutEngine as CoreLayoutEngine,
    LayoutMutation, LayoutPaintOutput, PrePaintInputUpdate, ScrollLayoutResult, ScrollMutation,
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
        Self::new_in(registry, Default::default())
    }

    pub fn new_in(registry: &LayoutRegistry, allocator: memory_allocator::MemoryAllocator) -> Self {
        Self {
            engine: CoreLayoutEngine::new_in(registry, allocator),
        }
    }

    /// An empty engine for one frame, created with its LocalFrameView's
    /// initial facts (LocalFrameView::LocalFrameView takes the frame, whose
    /// Page supplies device scale and Settings; LocalFrameView::
    /// SetLayoutSizeInternal sets the first layout size): the Page's shared
    /// `environment` and the frame's layout size and viewport. Later changes
    /// arrive through `Apply` (`SetFrameEnvironment`, `SetLayoutSize`, ...).
    #[inline]
    pub fn new_for_frame(
        registry: &LayoutRegistry,
        environment: std::sync::Arc<layout_base::internal::layout_input::FrameEnvironment>,
        available_size: layout_base::internal::layout_input::Size,
        viewport: Option<layout_base::internal::layout_input::ViewportGeometry>,
    ) -> Self {
        let mut engine = CoreLayoutEngine::new(registry);
        engine.InitializeFrameState(environment, available_size, viewport);
        Self { engine }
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
    /// The paint-input step at kLayoutClean that runs no layout: the
    /// resident result's FragmentData sidecars are updated in place for the
    /// PrePaint that borrows it (see [`PrePaintInputUpdate`]: a paint-only
    /// style change, the settled provisional result, animated paint-only
    /// styles). `updated` is false when the root needs layout and the caller
    /// must run [`Until::PrePaint`]. Replaces `PublishPaintData`,
    /// `RefreshTargetedPaintInputs` and `RefreshTargetedPaintData`.
    PaintInputs(PrePaintInputUpdate),
    /// The retained scroll update on the published fragments. With
    /// `offset_only` on a layout-clean tree only the scroll geometry and,
    /// when `refresh_cull_rect`, the CullRectUpdater baseline are refreshed
    /// (PaintLayerScrollableArea::UpdateScrollOffset ->
    /// SetNeedsPaintPropertyUpdate; no LocalFrameView::UpdateLayout runs).
    /// Otherwise layout runs (LocalFrameView::UpdateLayout) and the resident
    /// result is republished if the root LayoutResult changed. The scrollers
    /// are the ones whose resident PaintLayerScrollableArea took an offset
    /// since the last publication; nothing replays their offsets. The
    /// outcome is [`LayoutUpdateResult::scroll`]: its `update` is `None`
    /// when the engine refused it, and its `fallback` names why the
    /// retained-geometry path was not taken. Replaces `UpdateScrollLayout`.
    Scroll {
        offset_only: bool,
        refresh_cull_rect: bool,
    },
    /// LocalFrameView::UpdateLayout up to `kind`'s target with Layout
    /// choosing its own scope (layout_base `UpdateSettled`):
    /// `LayoutUpdateKind::Layout` is kLayoutClean (Document::
    /// UpdateStyleAndLayout), `LayoutUpdateKind::Paint` the layout step of
    /// the rendering lifecycle (RunStyleAndLayoutLifecyclePhases). Layout
    /// picks the targeted paint-only input refresh (pending paint-only
    /// styles, animated paint styles), the clean early return, or a layout
    /// that starts with the provisional font pass; the caller only loops
    /// while [`LayoutUpdateResult::font_pending`] (completing the system
    /// font queries and applying the font invalidation in between).
    ///
    /// R11 wave 1: this replaces `LayoutClean`, `PrePaint`, `Provisional`
    /// and `FinishProvisional`, which are removed in wave 2
    /// (`Settled(Layout)` / `Settled(Paint)` then take the `LayoutClean` /
    /// `PrePaint` names). `PaintInputs` stays only behind
    /// `dom::DOMLayoutMutations::{UpdatePaintInputs,
    /// UpdateAnimatedPaintInputs}` until their callers rely on `Settled`.
    Settled(layout_base::layout_boundary_support::LayoutUpdateKind),
    /// The same settled lifecycle, with the selected page cascade lent for
    /// all pages, including positioning continuations and named retries.
    Paginated(
        layout_base::layout_boundary_support::LayoutUpdateKind,
        &'a dyn layout_style::style::page_style::IPageStyleResolver,
    ),
}

/// What [`LayoutEngine::Update`] did.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LayoutUpdateResult {
    /// `LayoutClean` / `PrePaint`: layout or its published output advanced;
    /// false means the resident result still describes the current inputs
    /// (LayoutView::UpdateLayout's clean early return). `Provisional`:
    /// always true. `FinishProvisional`: the settled result became current.
    /// `Scroll`: the engine accepted the scroll update (`scroll.update` is
    /// `Some`).
    pub updated: bool,
    /// `Until::Scroll` only: retained geometry or a refreshed layout, and
    /// the fallback reason when the retained-geometry path was not taken.
    pub scroll: Option<ScrollLayoutResult>,
    /// `Until::Settled` only: the provisional pass left system-font queries
    /// for the embedding to complete; nothing was published, and the caller
    /// calls `Update` again after completing them.
    pub font_pending: bool,
    /// `Until::Settled`: LocalFrameView::UpdateLayout ran, i.e. the
    /// LayoutView needed layout when the call began (local_frame_view.cc
    /// UpdateLayout runs only while NeedsLayout()); publishing a layout-clean
    /// result's PrePaint inputs is not a layout. Other targets report
    /// `updated`.
    pub laid_out: bool,
}

impl LayoutUpdateResult {
    #[inline]
    fn Updated(updated: bool) -> Self {
        Self {
            updated,
            scroll: None,
            font_pending: false,
            laid_out: updated,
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
    ///
    /// `document` is the live Document the resident LayoutObjects stand
    /// for, leased for this call only (including a `TreeUpdate`
    /// transaction): LayoutObject::GetNode reads the real node through it,
    /// as Blink's LayoutObject reads its `Member<Node>`.
    #[inline]
    pub fn Apply(
        &mut self,
        document: &LayoutDocument,
        mutation: LayoutMutation<'_>,
    ) -> LifecycleInvalidation {
        let _lease = DocumentLease::new(document);
        let invalidation = MutationInvalidation(&mutation);
        let images = matches!(mutation, LayoutMutation::ImagesChanged(_));
        let custom_scrollbar = matches!(mutation, LayoutMutation::CustomScrollbarStyles { .. });
        if !self.engine.ApplyMutation(mutation) {
            return LifecycleInvalidation::NONE;
        }
        // CustomScrollbar::UpdateScrollbarParts (custom_scrollbar.cc:180-214):
        // only a thickness change needs layout; new part styles repaint.
        if custom_scrollbar && !self.engine.LastCustomScrollbarStyleNeedsLayout() {
            return LifecycleInvalidation::PAINT;
        }
        // LayoutImage::ImageChanged (layout_image.cc:139-196): only an
        // intrinsic-size change needs layout; new content repaints.
        if images && !self.engine.LastImagesChangeNeedsLayout() {
            return LifecycleInvalidation::PAINT;
        }
        invalidation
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
        // LocalFrameView::SetLayoutSizeInternal -> Document::
        // LayoutViewportWasResized -> LayoutView::SetNeedsLayout
        // (local_frame_view.cc:4075-4085).
        LayoutMutation::SetLayoutSize { .. } => LifecycleInvalidation::LAYOUT,
        // LocalFrameView::ForceLayoutForPagination changes the printed ICB.
        LayoutMutation::PageStyleChanged | LayoutMutation::SetPrintPageArea(_) => LifecycleInvalidation::LAYOUT,
        // Page::SetDeviceScaleFactor / Settings change ->
        // Page::SettingsChanged -> LayoutView::SetNeedsLayout for every frame
        // (page.cc).
        LayoutMutation::SetFrameEnvironment(_) => LifecycleInvalidation::LAYOUT,
        // Document::SetCompatibilityMode: a mode change before the body is
        // laid out changes quirks layout (document.cc).
        LayoutMutation::CompatibilityModeChanged(_) => LifecycleInvalidation::LAYOUT,
        // Fullscreen::FullscreenElementChanged -> LayoutView /
        // PaintLayerScrollableArea user-scrollability (fullscreen.cc).
        LayoutMutation::FullscreenElementChanged { .. } => LifecycleInvalidation::LAYOUT,
        // ImageResourceContent::NotifyObservers -> LayoutImage::ImageChanged:
        // LAYOUT for an intrinsic-size change, PAINT otherwise (refined in
        // `Apply` after the engine compared the geometry).
        LayoutMutation::ImagesChanged(_) => LifecycleInvalidation::LAYOUT,
        // LocalFrameView::SetBaseBackgroundColor -> SetNeedsPaintPropertyUpdate /
        // the root background repaints (local_frame_view.cc).
        LayoutMutation::SetBaseBackgroundColor(_) => LifecycleInvalidation::PAINT,
        // HTMLCanvasElement::DidDraw -> LayoutHTMLCanvas::InvalidatePaint
        // (layout_html_canvas.cc:99-112).
        LayoutMutation::CanvasesChanged(_) => LifecycleInvalidation::PAINT,
        // CSSFontSelector::FontsNeedUpdate -> Document::FontsNeedUpdate ->
        // LayoutView::InvalidateSubtreeLayoutForFontUpdates.
        LayoutMutation::FontCatalogChanged => LifecycleInvalidation::LAYOUT,
        // SVGImage::SetContainerSize -> the root LayoutSVGRoot's container
        // size -> LayoutView::SetNeedsLayout (svg_image.cc).
        LayoutMutation::SetDocumentImageContainer(_) => LifecycleInvalidation::LAYOUT,
        // The Document's class (ViewPainter::ShouldApplyRootBackgroundBehavior,
        // view_painter.cc:461-463) decides root background propagation.
        LayoutMutation::SetRootBackgroundBehavior(_) => LifecycleInvalidation::LAYOUT,
        // FontFallbackList invalidation -> Document::FontsNeedUpdate ->
        // LayoutObject::SetNeedsLayoutAndIntrinsicWidthsRecalc on shaped text
        // (font_face_cache.cc, layout_text.cc InvalidateSubtreeLayoutForFontUpdates).
        LayoutMutation::FontFallbackChanged => LifecycleInvalidation::LAYOUT,
        // FontFaceSet load completion -> LayoutView::
        // InvalidateSubtreeLayoutForFontUpdates (layout_view.cc): the
        // resident result stops being current until the next layout.
        LayoutMutation::InvalidateLayoutForFontUpdates => LifecycleInvalidation::LAYOUT,
        // Document::UpdateStyleAndLayoutTree -> Element::RebuildLayoutTree ->
        // ReattachLayoutTree = DetachLayoutTree + AttachLayoutTree
        // (element.cc), Element::DetachLayoutTree and Document::Shutdown's
        // DetachLayoutTree, all as LayoutTreeUpdate operations. Attachment
        // leaves layout dirty.
        LayoutMutation::TreeUpdate(_) | LayoutMutation::ResolveFirstLineStyles(_) => {
            LifecycleInvalidation::LAYOUT
        }
        // Element::RecalcOwnStyle -> LayoutObject::SetStyle with a layout
        // StyleDifference (layout_object.cc).
        LayoutMutation::SetStyle {
            retain_layout_result: false,
            ..
        } => LifecycleInvalidation::LAYOUT,
        // LayoutObject::SetStyle with a paint-only StyleDifference ->
        // SetShouldDoFullPaintInvalidation / SetNeedsPaintPropertyUpdate
        // (layout_object.cc).
        LayoutMutation::PaintStyle { .. }
        | LayoutMutation::SetStyle {
            retain_layout_result: true,
            ..
        } => LifecycleInvalidation::PAINT,
        // LayoutObject::UpdateFromElement / Element::AttributeChanged ->
        // SetNeedsLayoutAndIntrinsicWidthsRecalcAndFullPaintInvalidation.
        LayoutMutation::UpdateFromElement { .. } => LifecycleInvalidation::LAYOUT,
        // ScrollableArea::SetScrollOffset ->
        // PaintLayerScrollableArea::UpdateScrollOffset
        // (paint_layer_scrollable_area.cc).
        LayoutMutation::ScrollOffset { .. } => LifecycleInvalidation::SCROLL_OFFSET,
        // TextControlElement / editing text change ->
        // LayoutObject::SetNeedsLayoutAndIntrinsicWidthsRecalc.
        LayoutMutation::Editing { .. } => LifecycleInvalidation::LAYOUT,
        // FrameSelection / LayoutSelection owner installation; the next frame
        // repaints carets and selection.
        LayoutMutation::EditingState(_) => LifecycleInvalidation::VISUAL_UPDATE,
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
        },
        // ScrollableArea::FadeOverlayScrollbarsTimerFired /
        // PaintLayerScrollableArea::SetInResizeMode: scrollbar part repaint.
        LayoutMutation::Pointer(_) => LifecycleInvalidation::VISUAL_UPDATE,
        // Document::InvalidatePendingSVGResources ->
        // SVGResourceClient::ResourceContentChanged: client paint
        // invalidation and paint property updates, layout for a marker
        // client (svg_resources.cc:279-345).
        LayoutMutation::SVGResourceInvalidation(_) => LifecycleInvalidation::LAYOUT,
        // CustomScrollbar::UpdateScrollbarParts: a thickness change marks the
        // box for layout (custom_scrollbar.cc:189-203); refined to PAINT in
        // `Apply` when only part styles changed.
        LayoutMutation::CustomScrollbarStyles { .. } => LifecycleInvalidation::LAYOUT,
    }
}

/// Lifecycle door: LocalFrameView::UpdateLayout up to the caller's target.
impl LayoutEngine {
    ///
    /// `document` is leased for this call only, as for [`Self::Apply`].
    #[inline]
    pub fn Update(&mut self, document: &LayoutDocument, until: Until) -> LayoutUpdateResult {
        if let Until::Paginated(_, styles) = until {
            return layout_base::layout_engine::document_lease::WithPageStyles(
                document,
                styles,
                || self.UpdateLeased(until),
            );
        }
        let _lease = DocumentLease::new(document);
        self.UpdateLeased(until)
    }

    #[inline]
    fn UpdateLeased(&mut self, until: Until) -> LayoutUpdateResult {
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
            Until::PaintInputs(update) => {
                LayoutUpdateResult::Updated(self.engine.UpdatePrePaintInputs(update))
            }
            Until::Scroll {
                offset_only,
                refresh_cull_rect,
            } => {
                let scroll = self.engine.UpdateScrollLayout(offset_only, refresh_cull_rect);
                let updated = scroll.update.is_some();
                LayoutUpdateResult {
                    updated,
                    scroll: Some(scroll),
                    font_pending: false,
                    laid_out: updated,
                }
            }
            Until::Settled(kind) | Until::Paginated(kind, _) => {
                let settled = self.engine.UpdateSettled(kind);
                LayoutUpdateResult {
                    updated: settled.updated,
                    scroll: None,
                    font_pending: settled.font_pending,
                    laid_out: settled.laid_out,
                }
            }
        }
    }
}

/// Paint: boundary 4 (Layout -> Paint). Paint and Interaction borrow the
/// resident root fragment; Paint writes its per-fragment state through that
/// borrow. Nothing is handed out and returned.
impl LayoutEngine {
    /// LayoutView::GetPhysicalFragment(0) (core/layout/layout_view.cc): the
    /// borrowed root fragment of the resident result, with Layout's virtual
    /// tables lent for the borrow. Readers walk it under a Document lease
    /// (`PaintEngine::Update` opens its own; see
    /// `layout::lifecycle::DocumentLease`).
    #[inline]
    pub fn GetLayoutResult(&self) -> Option<LayoutPaintOutput<'_>> {
        self.engine.GetLayoutResult()
    }
}
