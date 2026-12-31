use crate::{PassBacking, RasterTarget};
use gfx::geometry::{Rect, Size};
use paint_artifact::cc::paint::filter_operations::FilterOperations;
use render_contracts::{RenderPassRequirements, RenderUpdate};
use skia::{
    include::core::SkSamplingOptions::SkSamplingOptions,
    src::{
        core::{SkMatrix::SkMatrix, SkPath::SkPath, SkRect::SkRect},
        image::SkImage::SkImage,
    },
};
use std::{collections::BTreeMap, io, sync::Arc};
use viz_common::draw_quad::RenderPassId;

pub struct Foreground<'a> {
    pub filters: &'a FilterOperations,
    pub source: Option<&'a PassBacking>,
    pub local: &'a SkMatrix,
    pub quad: Rect,
}

pub struct BackdropMask<'a> {
    pub image: &'a Arc<dyn SkImage>,
    pub source: &'a SkRect,
    pub dest: Rect,
    pub sampling: &'a SkSamplingOptions,
}

pub struct Backdrop<'a> {
    pub id: RenderPassId,
    pub filters: &'a FilterOperations,
    pub bounds: Option<&'a SkPath>,
    pub filter_matrix: &'a SkMatrix,
    pub visible: Rect,
    pub opacity: f32,
    pub viewport: Size,
    pub mask: Option<BackdropMask<'a>>,
}

/// Filter one pass at a time. The backend controls the cache lifetime.
/// A foreground result includes its expanded destination in pass space.
// Kept: SoftwareRenderer image and backdrop filters, impl in pass_filters.
pub trait IRenderPassFilterEngine {
    fn RetainBackdrops(&mut self, requirements: &BTreeMap<RenderPassId, RenderPassRequirements>);
    fn ClearBackdrops(&mut self);
    fn ApplyImageFilter(
        &mut self,
        request: Foreground<'_>,
    ) -> io::Result<Option<(PassBacking, Rect)>>;
    fn DrawBackdropFilter(
        &mut self,
        target: &mut RasterTarget<'_>,
        update: &mut RenderUpdate,
        request: Backdrop<'_>,
    ) -> io::Result<()>;
}
