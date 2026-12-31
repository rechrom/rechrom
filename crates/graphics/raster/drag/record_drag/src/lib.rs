//! Draw the frame's converted paint record with its call-time canvas snapshots.
//! Source: third_party/blink/renderer/core/clipboard/data_transfer.cc:455-491.
#![allow(non_snake_case)]

use paint_canvas::{draw_drag, play_record, ReplayFonts};
use raster_contracts::{DragRecord, DragSnapshots, DragTarget, IRecordDragEngine};
use std::io;

pub struct RecordDragEngine {
    fonts: ReplayFonts,
}

impl RecordDragEngine {
    pub fn new(fonts: ReplayFonts) -> Self {
        Self { fonts }
    }
}

impl IRecordDragEngine for RecordDragEngine {
    fn Draw(
        &self,
        target: DragTarget<'_>,
        record: &DragRecord,
        paint_offset: (f64, f64),
        scale: f32,
        snapshots: &DragSnapshots,
    ) -> io::Result<()> {
        draw_drag(target, |canvas| {
            canvas.translate(
                (-paint_offset.0 * f64::from(scale)) as f32,
                (-paint_offset.1 * f64::from(scale)) as f32,
            );
            canvas.scale(scale, scale);
            play_record(canvas, &self.fonts, record, snapshots)
        })
    }
}
