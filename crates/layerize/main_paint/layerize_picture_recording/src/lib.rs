#![allow(non_snake_case)]
//! cc/layers/picture_layer.cc:152-172 and solid_color_layer.cc:33-42.
use compositor_values::color4f::Color4f;
pub use layerize_commit::runtime::paint::{IPictureRecordingEngine, PictureSource};
use layerize_commit::{
    geometry::Size,
    paint::{CpuPaintValueServices, Picture},
    runtime::paint::SkPictureRecorder,
};
use std::sync::Arc;

pub struct PictureRecordingEngine;

impl IPictureRecordingEngine for PictureRecordingEngine {
    fn RecordPicture(
        &self,
        values: Arc<dyn CpuPaintValueServices>,
        size: Size,
        source: PictureSource<'_>,
    ) -> Arc<Picture> {
        let mut recorder = SkPictureRecorder::new(values);
        recorder.BeginRecording(size.width(), size.height());
        match source {
            PictureSource::SolidColor(color) => recorder.DrawColor(color),
            PictureSource::DisplayList { list, scrolls } => {
                recorder.Clear(Color4f::default());
                list.Raster(&mut recorder, Some(scrolls));
            }
        }
        recorder.FinishRecordingAsPicture()
    }
}
