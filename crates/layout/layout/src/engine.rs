//! `layout::LayoutEngine`: the public face of the core LayoutNG engine.
//!
//! The wrapper owns the core engine by value (no extra indirection) and
//! forwards a chosen set of methods with `#[inline]`, so other engines see
//! only these entry points instead of the core engine's full method set.
//!
//! UpdateTree synchronizes document objects, UpdateFrame receives frame
//! inputs and Layout advances the resident tree under a Document lease.

use foundation::LifecycleInvalidation;
use std::sync::Arc;
use layout_base::layout_engine::{
    DocumentLease, FormControlMutation, LayoutDocument, LayoutEngine as CoreLayoutEngine,
    LayoutMutation, LayoutTreeUpdate, PrePaintInputUpdate, ScrollLayoutResult,
};
use layout_base::layout_registry::LayoutRegistry;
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
        Self { engine: CoreLayoutEngine::new(registry) }
    }

    /// Share the immutable algorithm selection across independent layout trees.
    pub fn new_in(registry: Arc<LayoutRegistry>, allocator: memory_allocator::MemoryAllocator) -> Self {
        Self {
            engine: CoreLayoutEngine::new_in(registry, allocator),
        }
    }
}

pub use layout_base::layout_engine::SettledLayoutUpdate as LayoutUpdateResult;

impl LayoutEngine {
    /// Document::UpdateStyleAndLayoutTree (document.cc:2625-2672).
    /// A rejected local rebuild lets the document widen its attachment root.
    pub fn UpdateTree(
        &mut self,
        document: &LayoutDocument,
        update: LayoutTreeUpdate<'_>,
    ) -> LifecycleInvalidation {
        let paint_only = matches!(
            &update,
            LayoutTreeUpdate::SetStyle {
                retain_layout_result: true,
                ..
            }
        );
        if !self.engine.UpdateTree(document, update) {
            LifecycleInvalidation::NONE
        } else if paint_only {
            LifecycleInvalidation::PAINT
        } else {
            LifecycleInvalidation::LAYOUT
        }
    }

    /// Apply one outside input in place on the resident LayoutObjects
    /// (each owner marks its own dirty bits, as Blink's LayoutObject does)
    /// and report the lifecycle phases it made dirty. An empty value means
    /// the engine rejected the input (no resident owner, unchanged state, a
    /// cancelled timer), so a caller that offered an incremental update
    /// falls back to its complete one.
    ///
    /// `document` is the live Document the resident LayoutObjects stand
    /// for, leased for this call only.
    #[inline]
    pub(crate) fn ApplyFrameInput(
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
        LayoutMutation::PageStyleChanged | LayoutMutation::SetPrintPageArea(_) => {
            LifecycleInvalidation::LAYOUT
        }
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
        // `UpdateFrame` after the engine compared the geometry).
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
        // LayoutObject::SetStyle with a paint-only StyleDifference.
        LayoutMutation::PaintStyle { .. } => LifecycleInvalidation::PAINT,
        // ScrollableArea::SetScrollOffset ->
        // PaintLayerScrollableArea::UpdateScrollOffset
        // (paint_layer_scrollable_area.cc).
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
        // CustomScrollbar::UpdateScrollbarParts: a thickness change marks the
        // box for layout (custom_scrollbar.cc:189-203); refined to PAINT in
        // `UpdateFrame` when only part styles changed.
        LayoutMutation::CustomScrollbarStyles { .. } => LifecycleInvalidation::LAYOUT,
    }
}

impl LayoutEngine {
    /// LocalFrameView::UpdateLayout (local_frame_view.cc:854,2786).
    /// The caller leases the live document, including any page styles.
    #[inline]
    pub fn Layout(&mut self) -> LayoutUpdateResult {
        self.engine.Layout()
    }

    /// Paint-only changes reuse clean geometry. Refuse a dirty tree.
    pub(crate) fn UpdatePaintInputs(
        &mut self,
        document: &LayoutDocument,
        update: PrePaintInputUpdate,
    ) -> bool {
        let _lease = DocumentLease::new(document);
        self.engine.UpdatePrePaintInputs(update)
    }

    /// PaintLayerScrollableArea::UpdateScrollOffset can reuse geometry.
    pub(crate) fn UpdateScrollPaint(
        &mut self,
        document: &LayoutDocument,
        offset_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        let _lease = DocumentLease::new(document);
        self.engine
            .UpdateScrollLayout(offset_only, refresh_cull_rect)
    }
}
