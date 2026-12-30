//! Resource-observer notifications on the resident LayoutObject tree.
//!
//! Each method delivers one resource notification to the core engine and
//! returns its outcome (whether the LayoutImage needs layout, or how many
//! resident clients were invalidated), so they form a borrowed view rather
//! than `LayoutMutation` commands. The view borrows `&mut` because delivery
//! marks the observing LayoutObjects dirty in place, as the source
//! ImageResourceObserver::ImageChanged notifications do.

use std::sync::Arc;

use layout_base::fragment_tree::PaintResources;
use layout_base::internal::layout_input::PaintImage;
pub use layout_base::layout_engine::HTMLImageResourceUpdate;

use crate::LayoutEngine;

/// Borrowed resource-notification view over one [`LayoutEngine`].
// Kept: embedders implement this query surface for their own resident state.
pub trait ResourceQueries {
    /// ImageLoader::UpdateLayoutObject on the resident native LayoutImage.
    fn UpdateHTMLImageResource(
        &mut self,
        node_id: u64,
        update: image_resource::ImageResourceContentUpdate,
    ) -> Option<HTMLImageResourceUpdate>;

    /// Resource-observer notification for document images whose embedding
    /// environment changed; returns the invalidated client count.
    fn NotifyDocumentImageEnvironmentChanged(&mut self, images: &[PaintImage]) -> usize;

    /// Resource-observer notifications for a rebound document paint-resource
    /// catalog; returns the invalidated client count.
    fn NotifyPaintResourcesChanged(
        &mut self,
        previous: &[Arc<PaintResources>],
        current: &PaintResources,
    ) -> usize;
}

impl LayoutEngine {
    #[inline]
    pub fn Resources(&mut self) -> &mut dyn ResourceQueries {
        self
    }
}

impl ResourceQueries for LayoutEngine {
    #[inline]
    fn UpdateHTMLImageResource(
        &mut self,
        node_id: u64,
        update: image_resource::ImageResourceContentUpdate,
    ) -> Option<HTMLImageResourceUpdate> {
        self.engine.UpdateHTMLImageResource(node_id, update)
    }
    #[inline]
    fn NotifyDocumentImageEnvironmentChanged(&mut self, images: &[PaintImage]) -> usize {
        self.engine.NotifyDocumentImageEnvironmentChanged(images)
    }
    #[inline]
    fn NotifyPaintResourcesChanged(
        &mut self,
        previous: &[Arc<PaintResources>],
        current: &PaintResources,
    ) -> usize {
        self.engine.NotifyPaintResourcesChanged(previous, current)
    }
}
