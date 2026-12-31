//! Drag builders borrow Page inputs for a single synchronous draw. Only the
//! parent owns the bitmap, applies drag opacity and converts alpha for export.
use gfx::Size;
use std::io;

pub use cc_paint::CpuPaintRecord as DragRecord;
pub type DragText = [((f32, f32), font_engine::embedder::PlainTextPaint)];
pub type DragSnapshots =
    std::collections::BTreeMap<u32, canvas::child_paint_record::CanvasSnapshotReplacement>;

/// Source drag records and shaped link text share a Page's typefaces.
/// Source: data_transfer.cc:455-491 and drag_image.cc:202-270.
// Kept: embedder drag image replay, impl in drag_replay
pub trait IDragReplayEngine: Send + Sync {
    fn RasterizeLinkDragImage(
        &self,
        size: (i32, i32),
        scale: f32,
        text: &DragText,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>>;
    fn RasterizeDragImageRecord(
        &self,
        record: &DragRecord,
        layout_size: (f64, f64),
        paint_offset: (f64, f64),
        scale: f32,
        opacity: f32,
        snapshots: &DragSnapshots,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>>;
}

/// Tightly packed, initially transparent premultiplied RGBA8.
pub struct DragTarget<'a> {
    size: Size,
    pixels: &'a mut [u8],
}

impl<'a> DragTarget<'a> {
    pub fn new(size: Size, pixels: &'a mut [u8]) -> io::Result<Self> {
        if pixels.len() != crate::pixel_len(size)? {
            return Err(io::Error::other("drag storage does not match its size"));
        }
        Ok(Self { size, pixels })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn into_pixels(self) -> &'a mut [u8] {
        self.pixels
    }
}

/// Paint a shaped label and its background at the device scale.
// Kept: DragImage::Create(KURL, label, DSF), impl in link_drag
pub trait ILinkDragEngine: Send + Sync {
    fn Draw(
        &self,
        target: DragTarget<'_>,
        size: (i32, i32),
        scale: f32,
        text: &DragText,
    ) -> io::Result<()>;
}

/// Replay the converted frame record with the snapshots taken by its caller.
// Kept: DataTransfer::CreateDragImageForFrame, impl in record_drag
pub trait IRecordDragEngine: Send + Sync {
    fn Draw(
        &self,
        target: DragTarget<'_>,
        record: &DragRecord,
        paint_offset: (f64, f64),
        scale: f32,
        snapshots: &DragSnapshots,
    ) -> io::Result<()>;
}
