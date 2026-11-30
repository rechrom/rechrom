//! The Page's ChromeClient for DragController (core
//! `interaction_default::core::page::chrome_client::ChromeClient`), answered
//! by the embedding's frame owner (`MouseFrameGeometry`): it starts the
//! platform drag session and paints the drag images from the frame's
//! resident paint owners.

use crate::event_dispatch_unit::dispatcher::MouseFrameGeometryRef;
use interaction_default::core::page::chrome_client::{ChromeClient, DragImageResult};
use interaction_default::core::page::drag_controller::{
    DragOverlay, SystemDragRequest, SystemDragSupport,
};

/// The frame's ChromeClient for one call. `failed` reports whether the
/// current input already failed: a failed input starts no platform drag.
pub(crate) struct PageChromeClient<'a> {
    pub(crate) frame: MouseFrameGeometryRef,
    pub(crate) failed: Box<dyn Fn() -> bool + 'a>,
}

impl ChromeClient for PageChromeClient<'_> {
    fn StartDragging(&self, request: SystemDragRequest) -> SystemDragSupport {
        if (self.failed)() {
            return SystemDragSupport::Unsupported;
        }
        self.frame.StartSystemDrag(request)
    }
    fn DeviceScaleFactor(&self) -> Option<f32> {
        self.frame.DevicePixelRatio().map(|scale| scale as f32)
    }
    fn NodeImage(&self, node: u64) -> DragImageResult {
        self.frame.NodeDragImage(node)
    }
    fn DragImageForSelection(&self) -> std::io::Result<DragOverlay> {
        self.frame.SelectionDragOverlay()
    }
    fn DragImageForImage(&self, node: u64, size: (i32, i32)) -> DragImageResult {
        self.frame.ResourceDragImage(node, size)
    }
    fn DragImageForLink(&self, url: &str, label: &[u16]) -> DragImageResult {
        self.frame.LinkDragImage(url, label)
    }
}
