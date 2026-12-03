//! The Page's ChromeClient (core/page/chrome_client.h) as DragController
//! reaches it: the system drag (ChromeClient::StartDragging) and the drag
//! images painted for it. Both are genuine Page edges: the embedding owns the
//! platform drag session and paints the images from the frame's resident
//! paint owners (LocalFrame::DragImageForSelection / LocalFrame::NodeImage,
//! local_frame.cc; DragImage::Create, drag_image.cc). DragController keeps
//! the drag source policy, overlay geometry and request assembly
//! (drag_controller.cc).
use super::drag_controller::{DragOverlay, SystemDragRequest, SystemDragSupport};
use interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap;
use std::sync::Arc;

pub type DragImageResult = std::io::Result<Option<Arc<DragImageBitmap>>>;

// Kept: embedder service, Blink ChromeClient (implemented by the page chrome client).
pub trait ChromeClient {
    /// ChromeClient::StartDragging (chrome_client.h; drag_controller.cc
    /// DoSystemDrag): Unsupported when the platform has no drag session.
    fn StartDragging(&self, request: SystemDragRequest) -> SystemDragSupport;
    /// ChromeClient::GetScreenInfo(frame).device_scale_factor; None without
    /// the frame's widget.
    fn DeviceScaleFactor(&self) -> Option<f32>;
    /// LocalFrame::NodeImage(node) (local_frame.cc): the DataTransfer's
    /// setDragImage element painted on its own.
    fn NodeImage(&self, node: u64) -> DragImageResult;
    /// LocalFrame::DragImageForSelection (local_frame.cc), with its rect in
    /// the frame.
    fn DragImageForSelection(&self) -> std::io::Result<DragOverlay>;
    /// DragImageForImage (drag_controller.cc): the image element's resource
    /// painted at `size`.
    fn DragImageForImage(&self, node: u64, size: (i32, i32)) -> DragImageResult;
    /// DragController::DragImageForLink (drag_controller.cc): the link's URL
    /// and label laid out in the platform drag-image style.
    fn DragImageForLink(&self, url: &str, label: &[u16]) -> DragImageResult;
}
