//! The document operations a frame invokes. All DOM borrows must refer to
//! the arena returned by Handle, including after a navigation.
use super::DocumentEngine as NativeDocumentEngine;
use super::*;

/// A new frame or commit adopts the exact arena created for that document.
pub trait IDocumentEngine: 'static {
    fn for_document(&self, dom: Rc<RefCell<DOM>>) -> Rc<dyn IDocumentEngine>;
    fn arena(&self) -> &Rc<RefCell<DOM>>;
    fn HasRenderableRoot(&self) -> bool;
    fn AppendStyleSheet(&self, sheet: CSSStyleSheet) -> DocumentEffects;
    fn ApplyAnimationMutation(&self, mutation: animation::DocumentMutation) -> DocumentEffects;
    fn EnqueueCSSAnimationEvents(
        &self,
        events: Vec<animation::CSSAnimationEvent>,
    ) -> LifecycleInvalidation;
    fn ScrollEventTarget(&self, target_node_id: u64) -> Option<u64>;
    fn EnqueueScrollEventForScroller(&self, target_node_id: u64);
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
    fn ApplyDOMMutation(&self, mutation: &DOMMutation)
        -> Result<DocumentEffects, DOMMutationError>;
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

impl IDocumentEngine for NativeDocumentEngine {
    fn for_document(&self, dom: Rc<RefCell<DOM>>) -> Rc<dyn IDocumentEngine> {
        Rc::new(Self::FromHandle(dom))
    }
    fn arena(&self) -> &Rc<RefCell<DOM>> {
        &self.dom
    }
    #[inline]
    fn HasRenderableRoot(&self) -> bool {
        NativeDocumentEngine::HasRenderableRoot(self)
    }
    #[inline]
    fn AppendStyleSheet(&self, sheet: CSSStyleSheet) -> DocumentEffects {
        NativeDocumentEngine::AppendStyleSheet(self, sheet)
    }
    #[inline]
    fn ApplyAnimationMutation(&self, mutation: animation::DocumentMutation) -> DocumentEffects {
        NativeDocumentEngine::ApplyAnimationMutation(self, mutation)
    }
    #[inline]
    fn EnqueueCSSAnimationEvents(
        &self,
        events: Vec<animation::CSSAnimationEvent>,
    ) -> LifecycleInvalidation {
        NativeDocumentEngine::EnqueueCSSAnimationEvents(self, events)
    }
    #[inline]
    fn ScrollEventTarget(&self, target_node_id: u64) -> Option<u64> {
        NativeDocumentEngine::ScrollEventTarget(self, target_node_id)
    }
    #[inline]
    fn EnqueueScrollEventForScroller(&self, target_node_id: u64) {
        NativeDocumentEngine::EnqueueScrollEventForScroller(self, target_node_id)
    }
    #[inline]
    fn SetScrollOffset(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
        _scroll_type: ScrollType,
    ) -> LifecycleInvalidation {
        NativeDocumentEngine::SetScrollOffset(self, target_node_id, before, offset, _scroll_type)
    }
    #[inline]
    fn DidCompositorScroll(
        &self,
        target_node_id: u64,
        before: Offset,
        offset: Offset,
    ) -> LifecycleInvalidation {
        NativeDocumentEngine::DidCompositorScroll(self, target_node_id, before, offset)
    }
    #[inline]
    fn HasPendingScrollUpdates(&self) -> bool {
        NativeDocumentEngine::HasPendingScrollUpdates(self)
    }
    #[inline]
    fn PendingScrollUpdateCount(&self) -> usize {
        NativeDocumentEngine::PendingScrollUpdateCount(self)
    }
    #[inline]
    fn TakePendingScrollUpdates(&self) -> PendingScrollUpdates {
        NativeDocumentEngine::TakePendingScrollUpdates(self)
    }
    #[inline]
    fn DropPendingScrollUpdate(&self, node_id: u64) {
        NativeDocumentEngine::DropPendingScrollUpdate(self, node_id)
    }
    #[inline]
    fn EnqueueScrollEventForNode(&self, node_id: u64) {
        NativeDocumentEngine::EnqueueScrollEventForNode(self, node_id)
    }
    #[inline]
    fn HasPendingScrollEvents(&self) -> bool {
        NativeDocumentEngine::HasPendingScrollEvents(self)
    }
    #[inline]
    fn TakePendingScrollEvents(&self) -> Vec<u64> {
        NativeDocumentEngine::TakePendingScrollEvents(self)
    }
    #[inline]
    fn ResizeViewport(&self, layout_size: &mut Size, size: Size) -> LifecycleInvalidation {
        NativeDocumentEngine::ResizeViewport(self, layout_size, size)
    }
    #[inline]
    fn ApplyDOMMutation(
        &self,
        mutation: &DOMMutation,
    ) -> Result<DocumentEffects, DOMMutationError> {
        NativeDocumentEngine::ApplyDOMMutation(self, mutation)
    }
    #[inline]
    fn ApplyDOMMutationInTurn(
        &self,
        mutation: &DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<DocumentEffects, DOMMutationError> {
        NativeDocumentEngine::ApplyDOMMutationInTurn(self, mutation, turn)
    }
}
