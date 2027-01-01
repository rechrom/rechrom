//! LocalFrame drag images painted outside the lifecycle (local_frame.cc,
//! drag_controller.cc, LocalFrameView::PaintOutsideOfLifecycle). The frame
//! binding pins the original host for painting. The live Page handles
//! ChromeClient::StartDragging separately after source state is published.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/page/drag_controller.cc,
//! core/frame/local_frame.cc, core/page/chrome_client.h.
use super::drag_controller::DragOverlay;
use interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap;
use interaction_hit_testing::frame::{
    DragImageRequest, DragImageResult as PaintedResult, FrameHostBinding,
    PaintedDragImage,
};
use std::sync::Arc;

pub type DragImageResult = std::io::Result<Option<Arc<DragImageBitmap>>>;

pub struct DragImageFrame {
    pub binding: FrameHostBinding,
}

fn Bitmap(image: PaintedDragImage) -> Arc<DragImageBitmap> {
    Arc::new(DragImageBitmap {
        width: image.width,
        height: image.height,
        row_bytes: image.row_bytes,
        rgba8: image.rgba8,
    })
}

impl DragImageFrame {
    /// ChromeClient::GetScreenInfo(frame).device_scale_factor; None without
    /// the frame's view.
    pub fn DeviceScaleFactor(&self) -> Option<f32> {
        self.binding.ReadView(|view| view.DeviceScaleFactor()).ok()
    }
    /// LocalFrameView::PaintOutsideOfLifecycle of one image request.
    fn PaintImage(&self, request: DragImageRequest) -> DragImageResult {
        match self
            .binding
            .host
            .PaintDragImage(self.binding.frame, request)?
        {
            PaintedResult::Image(image) => Ok(image.map(Bitmap)),
            PaintedResult::Overlay { image, .. } => Ok(image.map(Bitmap)),
        }
    }
    /// LocalFrame::NodeImage(node) (local_frame.cc): the DataTransfer's
    /// setDragImage element painted on its own.
    pub fn NodeImage(&self, node: u64) -> DragImageResult {
        self.PaintImage(DragImageRequest::Node(node))
    }
    /// LocalFrame::DragImageForSelection (local_frame.cc), with its rect in
    /// the frame.
    pub fn DragImageForSelection(&self) -> std::io::Result<DragOverlay> {
        Ok(
            match self
                .binding
                .host
                .PaintDragImage(self.binding.frame, DragImageRequest::SelectionOverlay)?
            {
                PaintedResult::Overlay { image, rect } => DragOverlay {
                    image: image.map(Bitmap),
                    rect,
                },
                PaintedResult::Image(image) => DragOverlay {
                    image: image.map(Bitmap),
                    rect: gfx::Rect::default(),
                },
            },
        )
    }
    /// DragImageForImage (drag_controller.cc): the image element's resource
    /// painted at `size`.
    pub fn DragImageForImage(&self, node: u64, size: (i32, i32)) -> DragImageResult {
        self.PaintImage(DragImageRequest::Resource { node, size })
    }
    /// DragController::DragImageForLink (drag_controller.cc): the link's URL
    /// and label laid out in the platform drag-image style.
    pub fn DragImageForLink(&self, url: &str, label: &[u16]) -> DragImageResult {
        self.PaintImage(DragImageRequest::Link {
            url: url.to_owned(),
            label: label.to_vec(),
        })
    }
}
