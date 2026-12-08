//! The drag source frame's Page edges as DragController reaches them:
//! `frame->GetPage()->GetChromeClient().StartDragging(...)` (chrome_client.h;
//! drag_controller.cc DoSystemDrag), ChromeClient::GetScreenInfo's device
//! scale, and the drag images LocalFrame paints outside the lifecycle
//! (LocalFrame::NodeImage / DragImageForSelection, local_frame.cc;
//! DragImageForImage / DragImageForLink, drag_controller.cc;
//! LocalFrameView::PaintOutsideOfLifecycle). No trait: the frame's upward
//! doors are the Page's one ChromeClient and the frame tree's FrameHost.
//! DragController keeps the drag source policy, overlay geometry and request
//! assembly (drag_controller.cc).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/page/drag_controller.cc,
//! core/frame/local_frame.cc, core/page/chrome_client.h.
use super::drag_controller::{DragOverlay, SystemDragRequest, SystemDragSupport};
use interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap;
use interaction_hit_testing::frame::{
    ChromeClient, DragImageRequest, DragImageResult as PaintedResult, FrameHost,
    InteractionFrameId, PaintedDragImage,
};
use std::{rc::Rc, sync::Arc};

pub type DragImageResult = std::io::Result<Option<Arc<DragImageBitmap>>>;

/// The drag source LocalFrame with its Page's ChromeClient, for one drag
/// transaction.
pub struct DragSourceChromeClient<'a> {
    /// Page::GetChromeClient().
    pub chrome: Rc<dyn ChromeClient>,
    /// The frame tree's owner doors (LocalFrame / LocalFrameView).
    pub host: Rc<dyn FrameHost>,
    /// The source LocalFrame.
    pub frame: InteractionFrameId,
    /// Whether the current input already failed: a failed input starts no
    /// platform drag.
    pub failed: Box<dyn Fn() -> bool + 'a>,
}

fn Bitmap(image: PaintedDragImage) -> Arc<DragImageBitmap> {
    Arc::new(DragImageBitmap {
        width: image.width,
        height: image.height,
        row_bytes: image.row_bytes,
        rgba8: image.rgba8,
    })
}

impl DragSourceChromeClient<'_> {
    /// ChromeClient::StartDragging (chrome_client.h; drag_controller.cc
    /// DoSystemDrag): Unsupported when the platform has no drag session.
    pub fn StartDragging(&self, request: SystemDragRequest) -> SystemDragSupport {
        if (self.failed)() {
            return SystemDragSupport::Unsupported;
        }
        self.chrome.StartDragging(self.frame, request)
    }
    /// ChromeClient::GetScreenInfo(frame).device_scale_factor; None without
    /// the frame's view.
    pub fn DeviceScaleFactor(&self) -> Option<f32> {
        (*self.host)
            .ReadFrameView(self.frame, |view| view.DeviceScaleFactor())
            .ok()
    }
    /// LocalFrameView::PaintOutsideOfLifecycle of one image request.
    fn PaintImage(&self, request: DragImageRequest) -> DragImageResult {
        match self.host.PaintDragImage(self.frame, request)? {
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
                .host
                .PaintDragImage(self.frame, DragImageRequest::SelectionOverlay)?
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
