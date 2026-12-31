//! Create one offscreen image, draw through the selected receiver and
//! normalize alpha only after a successful draw.
#![allow(non_snake_case)]

use gfx::Size;
pub use image_drag::{ImageDragEngine, RasterizeDocumentDragImage};
use image_resource::ImmutableImageBitmap;
pub use link_drag::LinkDragEngine;
use paint_canvas::ReplayFonts;
use raster_contracts::IImageDragEngine;
use raster_contracts::{
    pixel_len, DragRecord, DragSnapshots, DragTarget, DragText, IDragReplayEngine, ILinkDragEngine,
    IRecordDragEngine,
};
pub use record_drag::RecordDragEngine;
use std::{io, sync::Arc};

pub struct DragReplayEngine {
    link: Box<dyn ILinkDragEngine>,
    record: Box<dyn IRecordDragEngine>,
    images: Arc<dyn IImageDragEngine>,
}

pub fn default_drag_replay(fonts: ReplayFonts) -> DragReplayEngine {
    DragReplayEngine::new(
        Box::new(LinkDragEngine::new(fonts.clone())),
        Box::new(RecordDragEngine::new(fonts)),
        Arc::new(ImageDragEngine),
    )
}

impl DragReplayEngine {
    pub fn new(
        link: Box<dyn ILinkDragEngine>,
        record: Box<dyn IRecordDragEngine>,
        images: Arc<dyn IImageDragEngine>,
    ) -> Self {
        Self {
            link,
            record,
            images,
        }
    }
}

// DragImage::Create (core/page/drag_image.cc:104-125) consumes the
// finished snapshot. No partially drawn pixels escape on failure.
fn snapshot(
    size: Size,
    opacity: f32,
    draw: impl FnOnce(DragTarget<'_>) -> io::Result<()>,
) -> io::Result<Option<ImmutableImageBitmap>> {
    if size.IsEmpty() {
        return Ok(None);
    }
    if !(0.0..=1.0).contains(&opacity) {
        return Err(io::Error::other("invalid drag-image transform/opacity"));
    }
    let len = pixel_len(size)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(len).map_err(io::Error::other)?;
    pixels.resize(len, 0);
    draw(DragTarget::new(size, &mut pixels)?)?;
    paint_canvas::finish_drag(size, pixels, opacity)
}

impl IDragReplayEngine for DragReplayEngine {
    fn ImageDrag(&self) -> Arc<dyn IImageDragEngine> {
        self.images.clone()
    }

    // core/page/drag_image.cc:202-218. Link labels use the device scale.
    fn RasterizeLinkDragImage(
        &self,
        size: (i32, i32),
        scale: f32,
        text: &DragText,
    ) -> io::Result<Option<ImmutableImageBitmap>> {
        let w = (size.0 as f32 * scale).floor() as u32;
        let h = (size.1 as f32 * scale).floor() as u32;
        if w > i32::MAX as u32 || h > i32::MAX as u32 {
            return Ok(None);
        }
        snapshot(Size::new(w as i32, h as i32), 1., |target| {
            self.link.Draw(target, size, scale, text)
        })
    }

    // core/clipboard/data_transfer.cc:455-491. The caller supplies the
    // visual viewport scale and the converted frame record.
    fn RasterizeDragImageRecord(
        &self,
        record: &DragRecord,
        layout_size: (f64, f64),
        paint_offset: (f64, f64),
        scale: f32,
        opacity: f32,
        snapshots: &DragSnapshots,
    ) -> io::Result<Option<ImmutableImageBitmap>> {
        if !scale.is_finite()
            || scale <= 0.
            || !layout_size.0.is_finite()
            || !layout_size.1.is_finite()
            || !paint_offset.0.is_finite()
            || !paint_offset.1.is_finite()
        {
            return Err(io::Error::other("invalid source drag-record geometry"));
        }
        let width = (layout_size.0 * f64::from(scale)).floor();
        let height = (layout_size.1 * f64::from(scale)).floor();
        if width <= 0. || height <= 0. {
            return Ok(None);
        }
        if width > i32::MAX as f64 || height > i32::MAX as f64 {
            return Err(io::Error::other(
                "drag-record surface exceeds raster limits",
            ));
        }
        snapshot(Size::new(width as i32, height as i32), opacity, |target| {
            self.record
                .Draw(target, record, paint_offset, scale, snapshots)
        })
    }
}
