//! The document layout contract. Views and fragments are borrowed for
//! one call chain, with no access to the backend's concrete owner.
#![allow(non_snake_case)]
use crate::views::{
    event_registry::EventRegistryQueries,
    form_control::FormControlQueries,
    pointer::PointerQueries,
    resource::ResourceQueries,
    scroll::{ScrollQueries, ScrollQueriesMut},
    selection::{SelectionQueries, SelectionQueriesMut},
};
use crate::{
    lifecycle::{LayoutDocument, LayoutUpdateResult, Until},
    mutation::LayoutMutation,
    queries::LayoutQuery,
    result::LayoutPaintOutput,
    LayoutEngine as NativeLayoutEngine,
};
use foundation::LifecycleInvalidation;

pub type SelectionView<'a> = &'a dyn SelectionQueries;
pub type SelectionViewMut<'a> = &'a mut dyn SelectionQueriesMut;
pub type ScrollView<'a> = &'a dyn ScrollQueries;
pub type ScrollViewMut<'a> = &'a mut dyn ScrollQueriesMut;

/// Operations exposed by a document layout engine to its embedder.
// Kept: the embedder can supply a different engine for each Page.
pub trait ILayoutEngine: 'static {
    /// Create independent document state with this implementation's algorithm set.
    fn for_document(&self, allocator: memory_allocator::MemoryAllocator) -> Self
    where
        Self: Sized;
    fn Apply(
        &mut self,
        document: &LayoutDocument,
        mutation: LayoutMutation<'_>,
    ) -> LifecycleInvalidation;
    fn Update(&mut self, document: &LayoutDocument, until: Until) -> LayoutUpdateResult;
    fn GetLayoutResult(&self) -> Option<LayoutPaintOutput<'_>>;
    fn EnqueueScrollEvents(&self, document: &LayoutDocument) -> Vec<u64>;
    fn TakeDetachedElements(&mut self) -> Vec<u64>;
    fn Query(&self) -> LayoutQuery<'_>;
    fn Scroll(&self) -> ScrollView<'_>;
    fn ScrollMut(&mut self) -> ScrollViewMut<'_>;
    fn Pointer(&self) -> &dyn PointerQueries;
    fn FormControl(&mut self) -> &mut dyn FormControlQueries;
    fn Resources(&mut self) -> &mut dyn ResourceQueries;
    fn Selection(&self) -> SelectionView<'_>;
    fn SelectionMut(&mut self) -> SelectionViewMut<'_>;
    fn EventRegistry(&self) -> &dyn EventRegistryQueries;
}

impl ILayoutEngine for NativeLayoutEngine {
    fn for_document(&self, allocator: memory_allocator::MemoryAllocator) -> Self {
        Self { engine: self.engine.ForDocument(allocator) }
    }
    #[inline]
    fn Apply(
        &mut self,
        document: &LayoutDocument,
        mutation: LayoutMutation<'_>,
    ) -> LifecycleInvalidation {
        NativeLayoutEngine::Apply(self, document, mutation)
    }
    #[inline]
    fn Update(&mut self, document: &LayoutDocument, until: Until) -> LayoutUpdateResult {
        NativeLayoutEngine::Update(self, document, until)
    }
    #[inline]
    fn GetLayoutResult(&self) -> Option<LayoutPaintOutput<'_>> {
        NativeLayoutEngine::GetLayoutResult(self)
    }
    #[inline]
    fn EnqueueScrollEvents(&self, document: &LayoutDocument) -> Vec<u64> {
        NativeLayoutEngine::EnqueueScrollEvents(self, document)
    }
    #[inline]
    fn TakeDetachedElements(&mut self) -> Vec<u64> {
        NativeLayoutEngine::TakeDetachedElements(self)
    }
    #[inline]
    fn Query(&self) -> LayoutQuery<'_> {
        NativeLayoutEngine::Query(self)
    }
    #[inline]
    fn Scroll(&self) -> ScrollView<'_> {
        NativeLayoutEngine::Scroll(self)
    }
    #[inline]
    fn ScrollMut(&mut self) -> ScrollViewMut<'_> {
        NativeLayoutEngine::ScrollMut(self)
    }
    #[inline]
    fn Pointer(&self) -> &dyn PointerQueries {
        NativeLayoutEngine::Pointer(self)
    }
    #[inline]
    fn FormControl(&mut self) -> &mut dyn FormControlQueries {
        NativeLayoutEngine::FormControl(self)
    }
    #[inline]
    fn Resources(&mut self) -> &mut dyn ResourceQueries {
        NativeLayoutEngine::Resources(self)
    }
    #[inline]
    fn Selection(&self) -> SelectionView<'_> {
        NativeLayoutEngine::Selection(self)
    }
    #[inline]
    fn SelectionMut(&mut self) -> SelectionViewMut<'_> {
        NativeLayoutEngine::SelectionMut(self)
    }
    #[inline]
    fn EventRegistry(&self) -> &dyn EventRegistryQueries {
        NativeLayoutEngine::EventRegistry(self)
    }
}
