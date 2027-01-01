//! Layout owns its resident state. The document supplies edits and the
//! frame supplies constraints and commands. Neither creates another engine.
#![allow(non_snake_case)]
use crate::{
    lifecycle::{LayoutDocument, LayoutUpdateResult},
    mutation::{FrameUpdate, LayoutTreeUpdate, ScrollResult, ScrollUpdate},
    queries::LayoutQuery,
    result::FragmentTree,
    LayoutEngine,
};
use foundation::LifecycleInvalidation;

// Kept: the embedder can supply a different engine for each Page.
pub trait ILayoutEngine: 'static {
    fn UpdateTree(
        &mut self,
        document: &LayoutDocument,
        update: LayoutTreeUpdate<'_>,
    ) -> LifecycleInvalidation;
    fn UpdateFrame(&mut self, update: FrameUpdate<'_, '_>) -> LifecycleInvalidation;
    /// Submit scroll work without entering layout or publishing paint data.
    fn UpdateScroll(&mut self, update: ScrollUpdate<'_>) -> ScrollResult;
    /// Advance to kLayoutClean under the current document lease.
    fn Layout(&mut self) -> LayoutUpdateResult;
    fn Query(&self) -> LayoutQuery<'_>;
    fn Fragments(&self) -> Option<FragmentTree<'_>>;
}

impl ILayoutEngine for LayoutEngine {
    #[inline]
    fn UpdateTree(
        &mut self,
        document: &LayoutDocument,
        update: LayoutTreeUpdate<'_>,
    ) -> LifecycleInvalidation {
        LayoutEngine::UpdateTree(self, document, update)
    }
    #[inline]
    fn UpdateFrame(&mut self, update: FrameUpdate<'_, '_>) -> LifecycleInvalidation {
        LayoutEngine::UpdateFrame(self, update)
    }
    #[inline]
    fn UpdateScroll(&mut self, update: ScrollUpdate<'_>) -> ScrollResult {
        LayoutEngine::UpdateScroll(self, update)
    }
    #[inline]
    fn Layout(&mut self) -> LayoutUpdateResult {
        LayoutEngine::Layout(self)
    }
    #[inline]
    fn Query(&self) -> LayoutQuery<'_> {
        LayoutEngine::Query(self)
    }
    #[inline]
    fn Fragments(&self) -> Option<FragmentTree<'_>> {
        LayoutEngine::Fragments(self)
    }
}
