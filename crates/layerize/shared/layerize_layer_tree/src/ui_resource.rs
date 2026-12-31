//! cc UI resources the main LayerTreeHost creates and the impl
//! LayerTreeHostImpl uploads: cc/resources/ui_resource_bitmap.h:24-65 (the bitmap
//! PaintedScrollbarLayer paints, cc/layers/painted_scrollbar_layer.cc:322-361) and
//! cc/resources/ui_resource_request.h:17-43 (queued by
//! UIResourceManager::CreateUIResource / DeleteUIResource,
//! cc/resources/ui_resource_manager.cc:22-50, and carried by
//! CommitState::ui_resource_request_queue, commit_state.h:170). Both are shared cc values; the
//! impl request facet (LayerTreeImpl::ProcessUIResourceRequestQueue) is
//! implemented impl-side.
use super::{
    geometry::Size,
    values::{UIResourceId, UIResourceRequestType},
};
use std::sync::Arc;

// Source: cc/resources/ui_resource_bitmap.h:28-32 UIResourceFormat (the
// formats this translation produces).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostUIBitmapFormat {
    RGBA8,
    ETC1,
}

// Source: cc/resources/ui_resource_bitmap.h:34-61 (the getters
// LayerTreeHostImpl::CreateUIResource reads).
// Kept: impl family (compositor plan). The compositor's generic
// HostUIResourceTypes bounds its `UIBitmap` by it; `UIBitmap` is the one impl.
pub trait HostUIResourceBitmap {
    fn GetFormat(&self) -> HostUIBitmapFormat;
    fn GetSize(&self) -> Size;
    fn GetOpaque(&self) -> bool;
    fn GetPixels(&self) -> &[u8];
    fn row_bytes(&self) -> usize;
}

/// cc::UIResourceBitmap: a shared immutable pixel allocation
/// (sk_sp<SkPixelRef> pixel_ref_, ui_resource_bitmap.h:69).
#[derive(Clone)]
pub struct UIBitmap(pub Arc<RawUIBitmap>);
impl UIBitmap {
    /// Source: cc/resources/ui_resource_bitmap.cc:79-100
    /// UIResourceBitmap(const SkBitmap&): the N32 pixels the main half
    /// painted (PaintedScrollbarLayer::RasterizeScrollbarPart,
    /// cc/layers/painted_scrollbar_layer.cc:322-361; ui_resource_bitmap.h:41).
    pub fn FromPixels(size: Size, pixels: Vec<u8>, row_bytes: usize, opaque: bool) -> Self {
        Self(Arc::new(RawUIBitmap::new(size, pixels, row_bytes, opaque)))
    }
    /// The empty bitmap a DELETE request carries
    /// (UIResourceRequest(Type, UIResourceId), ui_resource_request.h:24; its
    /// payload is not read by LayerTreeHostImpl for that request type).
    pub fn Empty() -> Self {
        Self::FromPixels(Size::default(), Vec::new(), 0, false)
    }
    // Source: cc/resources/ui_resource_bitmap.h:43-56.
    pub fn GetFormat(&self) -> HostUIBitmapFormat {
        HostUIBitmapFormat::RGBA8
    }
    pub fn GetSize(&self) -> Size {
        self.0.size
    }
    pub fn GetOpaque(&self) -> bool {
        self.0.opaque
    }
    pub fn GetPixels(&self) -> &[u8] {
        &self.0.pixels
    }
    pub fn row_bytes(&self) -> usize {
        self.0.row_bytes
    }
}
impl HostUIResourceBitmap for UIBitmap {
    fn GetFormat(&self) -> HostUIBitmapFormat {
        UIBitmap::GetFormat(self)
    }
    fn GetSize(&self) -> Size {
        UIBitmap::GetSize(self)
    }
    fn GetOpaque(&self) -> bool {
        UIBitmap::GetOpaque(self)
    }
    fn GetPixels(&self) -> &[u8] {
        UIBitmap::GetPixels(self)
    }
    fn row_bytes(&self) -> usize {
        UIBitmap::row_bytes(self)
    }
}

/// The RGBA8 SkBitmap pixels a UIResourceBitmap is created from.
pub struct RawUIBitmap {
    size: Size,
    pixels: Vec<u8>,
    row_bytes: usize,
    opaque: bool,
}
impl RawUIBitmap {
    pub fn new(size: Size, pixels: Vec<u8>, row_bytes: usize, opaque: bool) -> Self {
        debug_assert_eq!(pixels.len(), row_bytes * size.height().max(0) as usize);
        Self {
            size,
            pixels,
            row_bytes,
            opaque,
        }
    }
}

// Source: cc/resources/ui_resource_request.h:17-56. The bitmap is the shared
// immutable allocation; a DELETE request carries the empty bitmap (its
// payload is not read by LayerTreeHostImpl for that request type).
pub struct UIResourceRequest {
    pub kind: UIResourceRequestType,
    pub id: UIResourceId,
    pub bitmap: UIBitmap,
}
impl UIResourceRequest {
    /// Source: cc/resources/ui_resource_request.h:25
    /// UIResourceRequest(Type, UIResourceId, const UIResourceBitmap&).
    pub fn new(kind: UIResourceRequestType, id: UIResourceId, bitmap: UIBitmap) -> Self {
        Self { kind, id, bitmap }
    }
    /// Source: cc/resources/ui_resource_request.h:24
    /// UIResourceRequest(Type, UIResourceId) (the DELETE request).
    pub fn WithoutBitmap(kind: UIResourceRequestType, id: UIResourceId) -> Self {
        Self::new(kind, id, UIBitmap::Empty())
    }
}
