//! The frame and Window share one document identity. Every borrow refers
//! to the arena selected at commit, including after a navigation.
#![allow(non_snake_case)]

use cssom::CSSStyleSheet;
use dom::{
    dom_mutation::{DOMMutation, DOMMutationError},
    Document, DOM,
};
use layout::values::{Offset, Size};
use layout_style::style::scroll_enums::mojom::blink::ScrollType;
use std::{
    cell::{Ref, RefCell, RefMut},
    rc::Rc,
};

// The typed DOM-mutation entry and its effect values live in DOM
// (`dom::document_mutation`) so script bindings reach them without this
// assembly-tier owner; re-exported for the Page callers that name them here.
pub use dom::document_mutation::{ConnectedSubtreeRequest, DocumentEffects, ResourceRequest};
use foundation::LifecycleInvalidation;

/// An external scroll offset for one scroller: the compositor's reflected
/// offset, a ProgrammaticScrollAnimator tick or an Element.scrollTop write.
/// The Page applies it to Layout's resident PaintLayerScrollableArea, the
/// offset's only owner, and records it with `IDocumentEngine::SetScrollOffset`.
#[derive(Clone, Default)]
pub struct ScrollMutation {
    pub target_node_id: u64,
    pub offset: Offset,
    /// Source: mojom::blink::ScrollType. This survives coalescing so the
    /// resident ScrollableArea can distinguish explicit scrolls from layout
    /// side effects and notify the macOS painted-scrollbar animator.
    pub scroll_type: ScrollType,
}

/// The host's new frame size (WebFrameWidgetImpl::SetVisualProperties ->
/// WebViewImpl::Resize -> LocalFrameView::Resize). It reaches the frame only
/// through `IDocumentEngine::ResizeViewport`.
#[derive(Clone, Default)]
pub struct ViewportMutation {
    pub size: Size,
}

pub use layout::values::PendingScrollUpdate;

/// The scrollers this document's ScrollableAreas moved since the last
/// lifecycle refreshed their paint properties.
#[derive(Default)]
pub struct PendingScrollUpdates {
    pub updates: Vec<PendingScrollUpdate>,
    /// The offsets were reflected from the compositor
    /// (ScrollableArea::DidCompositorScroll): the impl tree already shows
    /// them, so the lifecycle need not re-record Paint to restate them.
    pub compositor_owned: bool,
}

/// A new frame or commit adopts the exact arena created for that document.
// Kept: embedders supply their document owner through DocumentEngines.
pub trait IDocumentEngine: 'static {
    fn for_document(&self, dom: Rc<RefCell<DOM>>) -> Rc<dyn IDocumentEngine>;
    fn arena(&self) -> &Rc<RefCell<DOM>>;
    fn HasRenderableRoot(&self) -> bool;
    fn AppendStyleSheet(&self, sheet: CSSStyleSheet) -> DocumentEffects {
        self.AppendStyleSheetTo(self.arena().borrow_mut().GetDocumentMut(), sheet)
    }
    /// The streaming parser lends the live Document while the facade is
    /// swapped out. Use this borrow directly, without borrowing arena().
    fn AppendStyleSheetTo(&self, document: &mut Document, sheet: CSSStyleSheet) -> DocumentEffects;
    /// Finish one external SVG use request. Failed loads have no markup.
    fn DidLoadSVGResourceDocument(
        &self,
        url: &str,
        markup: Option<String>,
    ) -> LifecycleInvalidation;
    fn ApplyAnimationMutation(&self, mutation: animation_data::DocumentMutation)
        -> DocumentEffects;
    fn EnqueueCSSAnimationEvents(
        &self,
        events: Vec<animation_data::CSSAnimationEvent>,
    ) -> LifecycleInvalidation;
    fn ScrollEventTarget(&self, target_node_id: u64) -> Option<u64>;
    fn EnqueueScrollEventForScroller(&self, target_node_id: u64);
    /// Layout already published these offsets during clamping or anchoring.
    /// Retire the corresponding paint work before delivering scroll events.
    fn DidLayoutScroll(&self, scrollers: &[u64]);
    fn SetScrollOffset(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
        _scroll_type: ScrollType,
    ) -> LifecycleInvalidation;
    fn DidCompositorScroll(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
    ) -> LifecycleInvalidation;
    fn HasPendingScrollUpdates(&self) -> bool;
    fn PendingScrollUpdateCount(&self) -> usize;
    fn TakePendingScrollUpdates(&self) -> PendingScrollUpdates;
    fn DropPendingScrollUpdate(&self, node_id: u64);
    fn EnqueueScrollEventForNode(&self, node_id: u64);
    fn HasPendingScrollEvents(&self) -> bool;
    fn TakePendingScrollEvents(&self) -> Vec<u64>;
    fn ResizeViewport(&self, layout_size: &mut Size, size: Size) -> LifecycleInvalidation;
    fn ApplyDOMMutation(
        &self,
        mutation: &DOMMutation,
    ) -> Result<DocumentEffects, DOMMutationError> {
        self.ApplyDOMMutationInTurn(mutation, None)
    }
    fn ApplyDOMMutationInTurn(
        &self,
        mutation: &DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError>;
}

// Derive every borrow from one owner. Implementations cannot accidentally
// expose a different arena to script, navigation and lifecycle consumers.
impl dyn IDocumentEngine {
    pub fn Handle(&self) -> Rc<RefCell<DOM>> {
        self.arena().clone()
    }
    pub fn Cell(&self) -> &RefCell<DOM> {
        self.arena()
    }
    pub fn borrow(&self) -> Ref<'_, DOM> {
        self.Cell().borrow()
    }
    pub fn borrow_mut(&self) -> RefMut<'_, DOM> {
        self.Cell().borrow_mut()
    }
}
