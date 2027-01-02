#![allow(non_snake_case)]

use crate::{style_state::StyleUpdateImpact, DOM};
use cssom::CSSDeclaration;
use paint_input_types::layout_input::TrackedElementSubRect;

/// Lifecycle admission uses the document's existing accumulated impact and
/// geometry revision; these methods do not resolve or copy a separate tree.
impl DOM {
    pub fn GetStyleImpact(&self) -> StyleUpdateImpact {
        self.GetDocument().StyleState().impact
    }

    pub fn GetMeasurementGeometryRevision(&self) -> u64 {
        self.GetDocument()
            .StyleState()
            .measurement_geometry_revision
    }

    pub fn InvalidateLayout(&mut self) {
        self.GetDocumentMut().RequireLayoutTree("InvalidateLayout");
        self.InvalidateLayoutGeometry();
    }

    /// Mark source geometry stale while retaining the resident LayoutObject
    /// tree. Layout's environment doors invalidate the root LayoutResult by
    /// themselves; rebuilding every DOM input is unnecessary when topology is
    /// unchanged.
    pub fn InvalidateLayoutGeometry(&mut self) {
        self.GetDocumentMut()
            .StyleStateMut()
            .impact
            .Merge(StyleUpdateImpact::LAYOUT);
    }

    /// StyleEngine::FontsNeedUpdate (core/css/style_engine.cc:1373-1385),
    /// reached through CSSFontSelector::FontFaceInvalidated
    /// (core/css/css_font_selector.cc:158-160) when the document's
    /// FontFaceCache gained, replaced or lost a face. Blink invalidates the
    /// matched-properties cache and marks font-dependent style dirty, which
    /// then invalidates affected layout. Rechrom resolves ch/ex/cap/ic into
    /// the immutable ComputedStyle length, so style is re-resolved; the
    /// resident LayoutObject topology is kept and only its geometry is stale.
    /// StyleEngine::InvalidateStyleAndLayoutForFontUpdates
    /// (style_engine.cc:1341-1361) runs Node::
    /// MarkSubtreeNeedsStyleRecalcForFontUpdates over the document: the
    /// elements whose style read font metrics (ch, ex, ...) are marked here,
    /// and `fonts_need_update` asks the StyleEngine to drop its
    /// MatchedPropertiesCache at its next Update.
    pub fn FontsNeedUpdate(&mut self) -> foundation::LifecycleInvalidation {
        let document = self.GetDocumentMut();
        document.StyleState().fonts_need_update.set(true);
        document.InvalidateStylesForFontMetrics();
        self.InvalidateLayoutGeometry();
        foundation::LifecycleInvalidation::STYLE | foundation::LifecycleInvalidation::LAYOUT
    }

    #[track_caller]
    pub fn InvalidatePaint(&mut self) {
        let caller = std::panic::Location::caller();
        browser_tracing::instant(
            "lifecycle",
            "DOM.InvalidatePaint",
            &[("source_line", caller.line() as f64)],
        );
        self.GetDocumentMut()
            .StyleStateMut()
            .impact
            .Merge(StyleUpdateImpact {
                paint: true,
                ..Default::default()
            });
    }

    /// Targeted equivalent of Blink's
    /// ScrollControlWasSetNeedsPaintInvalidation. The resident LayoutObject
    /// already owns the changed scrollbar values; this only admits its owning
    /// fragment to the next paint refresh when no composited layer handled the
    /// direct invalidation.
    pub fn InvalidatePaintForNode(&mut self, node_id: u64) -> bool {
        if self.GetDocument().FindNodeById(node_id).is_none() {
            return false;
        }
        let state = self.GetDocumentMut().StyleStateMut();
        state.paint_style_nodes.insert(node_id);
        state.impact.Merge(StyleUpdateImpact {
            paint: true,
            ..Default::default()
        });
        true
    }

    pub fn SetRegionCaptureCropId(&mut self, node_id: u64, crop_id: [u64; 2]) -> bool {
        self.GetDocumentMut()
            .SetRegionCaptureCropId(node_id, crop_id)
    }

    pub fn SetTrackedElementSubRect(
        &mut self,
        node_id: u64,
        tracked: TrackedElementSubRect,
    ) -> bool {
        self.GetDocumentMut()
            .SetTrackedElementSubRect(node_id, tracked)
    }

    pub fn ClearTrackedElementSubRect(&mut self, node_id: u64, feature: i32) -> bool {
        self.GetDocumentMut()
            .ClearTrackedElementSubRect(node_id, feature)
    }

    pub fn DidCommitPaint(&mut self) {
        let state = self.GetDocumentMut().StyleStateMut();
        state.impact = Default::default();
        state.layout_inputs_require_tree = false;
        state.layout_tree_roots.clear();
        state.child_needs_reattach_layout_tree.clear();
        state.layout_reattach_nodes.clear();
        state.layout_style_nodes.clear();
        state.paint_style_nodes.clear();
        state.paint_style_requires_export = false;
    }

    pub fn SetAnimationStyle(
        &mut self,
        node_id: u64,
        effect_id: u64,
        declarations: Vec<CSSDeclaration>,
    ) {
        self.GetDocumentMut()
            .SetAnimationStyle(node_id, effect_id, declarations);
    }

    pub fn SetTransitionStyle(
        &mut self,
        node_id: u64,
        effect_id: u64,
        declarations: Vec<CSSDeclaration>,
    ) {
        self.GetDocumentMut()
            .SetTransitionStyle(node_id, effect_id, declarations);
    }

    pub fn NeedsStyleSheetParsing(&self, node_id: u64) -> bool {
        self.GetDocument().NeedsStyleSheetParsing(node_id)
    }
}
