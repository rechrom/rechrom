//! Resource notifications are synchronous frame inputs.

use std::sync::Arc;

use layout_base::fragment_tree::PaintResources;
use layout_base::internal::layout_input::PaintImage;
pub use layout_base::layout_engine::HTMLImageResourceUpdate;

use crate::LayoutEngine;

/// Borrowed resource-notification view over one [`LayoutEngine`].
impl LayoutEngine {
    #[inline]
    pub(crate) fn UpdateHTMLImageResource(
        &mut self,
        node_id: u64,
        update: image_resource::ImageResourceContentUpdate,
    ) -> Option<HTMLImageResourceUpdate> {
        self.engine.UpdateHTMLImageResource(node_id, update)
    }
    #[inline]
    pub(crate) fn NotifyDocumentImageEnvironmentChanged(&mut self, images: &[PaintImage]) -> usize {
        self.engine.NotifyDocumentImageEnvironmentChanged(images)
    }
    #[inline]
    pub(crate) fn NotifyPaintResourcesChanged(
        &mut self,
        previous: &[Arc<PaintResources>],
        current: &PaintResources,
    ) -> usize {
        self.engine.NotifyPaintResourcesChanged(previous, current)
    }
}
