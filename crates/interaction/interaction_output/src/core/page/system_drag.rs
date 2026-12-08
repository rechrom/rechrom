// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/page/chrome_client.h StartDragging
// (the WebDragData, allowed operations, drag image, cursor offset and drag
// object rect DragController::DoSystemDrag hands it, drag_controller.cc).
//
// Defined in the output leaf so the upward ChromeClient next to FrameView can
// name it; `interaction_default::core::page::drag_controller` re-exports it.

use std::sync::Arc;

use crate::core::clipboard::web_drag_data::{DragImageBitmap, WebDragData};

/// Immutable ChromeClient::StartDragging packet. The live DataTransfer and DOM
/// identities stay on the document sequence; only serialized data and immutable
/// raster pixels cross to the native host.
#[derive(Clone)]
pub struct SystemDragRequest {
    pub data: WebDragData,
    pub source_operations: u32,
    pub image: Option<Arc<DragImageBitmap>>,
    pub cursor_offset: (i32, i32),
    pub drag_object_rect: gfx::Rect,
    pub pointer_id: i32,
}
/// Whether the embedder started the OS drag (WebFrameWidget drag support).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemDragSupport {
    Supported,
    Unsupported,
}
