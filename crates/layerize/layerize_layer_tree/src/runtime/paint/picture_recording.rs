//! Input to cc::Layer::GetPicture. The layer borrows its display list and
//! resolves live scroll offsets before recording begins.
use super::{ContentDisplayItemList, CpuPaintValueServices, Picture, SkPictureRecorder};
use crate::{geometry::Size, ScrollOffsetMap};
use compositor_values::color4f::Color4f;
use std::sync::Arc;

pub enum PictureSource<'a> {
    SolidColor(Color4f),
    DisplayList {
        list: &'a ContentDisplayItemList,
        scrolls: &'a ScrollOffsetMap,
    },
}

// Kept: cc/layers/picture_layer.cc:152-172 and solid_color_layer.cc:33-42.
pub trait IPictureRecordingEngine: Send + Sync {
    fn RecordPicture(
        &self,
        values: Arc<dyn CpuPaintValueServices>,
        size: Size,
        source: PictureSource<'_>,
    ) -> Arc<Picture>;
}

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
